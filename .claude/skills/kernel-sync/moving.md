# Step 3: the pin and what follows it

Do all of it before the first build. The rules for patches are in
[third_party/solidcraft/README.md](../../../third_party/solidcraft/README.md).

## The pin and the patches

```sh
up rev-parse "$NEW^{commit}" "$NEW^{tree}"
```

Put `tag`, `commit` and `tree` into `third_party/solidcraft/PIN`, all three, then
`make cad-fetch`. It checks the ids, applies the patches and stops with a name when

- **a `keep` path is gone**: find where the file went, and change the line.
  `up log --full-history --diff-filter=D --format='%h %s' $OLD..$NEW -- <path>` names
  the commit;
- **a patch does not apply**: read its first lines, which give its reason. Upstream
  mended the same: take the patch out, and prove it with the test that came with it.
  Only the lines moved: remake it as README.md says. Its purpose cannot be kept: stop.
  Patches that keep upstream's name and mark out of what we ship are never dropped.

A patch added, changed or taken out is part of the name a built part is kept under
(`cad/identity.rs`), so CLI and worker must both be built again and every saved part is
compared once. The gate compares the fixtures' locks and the evidence by the kernel's
source alone, so they stay as they are. Change the patch file's text, its reason included,
before the build and not after: one changed word compiles the crate anew, 20 minutes.

`src/` is replaced at each fetch. Never edit it.

## The compiler

`cad/rust-toolchain.toml` gets the `channel` of `$R/rust-toolchain.toml`. If the
kernel's `rust-version`, in `src/Cargo.toml` and `src/solidcore/Cargo.toml` under
`third_party/solidcraft/`, is newer than the root's `rust-toolchain.toml`, the product
needs another compiler too. That is a change of its own: make it in a commit before the
move, with `make check-fast` passing at OLD, and say so in the report.

## The lock

```sh
cp third_party/solidcraft/src/Cargo.lock cad/Cargo.lock
(cd cad && cargo metadata --format-version 1 >/dev/null)
lock() { awk -F'"' '/^name = /{n=$2} /^version = "/{print n, $2}' | LC_ALL=C sort; }
git show HEAD:cad/Cargo.lock | lock >"$W/lock.old"; lock <cad/Cargo.lock >"$W/lock.new"
diff "$W/lock.old" "$W/lock.new"
```

`cargo metadata` drops what we do not use. Copying brings every version back to the one
upstream tests with, so some go down; that is right [v0.78.0]. A crate it cannot find by
path is one the closure gained: add its folder as a `keep` line to `PIN` and fetch
again.

Compare names **and** versions. For each package that is new:

1. Its licence. The sources are in `~/.cargo/registry/src/*/<crate>-<version>/`. GPL,
   AGPL or LGPL as the only choice, a network client, a signing or cipher crate, or a
   GPU or UI toolkit: stop.
2. A row in the table "CAD kernel" of `NOTICE.md`, if it is upstream's own work or has a
   NOTICE file.
3. The text of that NOTICE, whole, as a file in `LICENSES/`, if it has one.

A package that only changed its version changes its row in `NOTICE.md`, if it has one.
It is easy to miss when no name is new [v0.79.0].

## Notices

In the table "CAD kernel" of `NOTICE.md` the SolidCraft row names the version, tag and
commit: change all three. The SolidCore row has a version of its own
(`grep -m1 '^version' third_party/solidcraft/src/solidcore/crates/solidcore/Cargo.toml`).
The row "SolidCraft" among the ported source code names the commit whose files we
followed last: change it only when you take something over below.

The texts in `LICENSES/` are upstream's, byte for byte. These must print nothing, or the
text is copied anew:

```sh
S=third_party/solidcraft/src
git diff --no-index --stat $S/NOTICE LICENSES/SolidCraft-NOTICE.txt
git diff --no-index --stat $S/LICENSE-MIT LICENSES/SolidCraft-MIT.txt
git diff --no-index --stat $S/solidcore/NOTICE LICENSES/SolidCore-NOTICE.txt
git diff --no-index --stat $S/solidcore/LICENSE LICENSES/SolidCore-Apache-2.0.txt
```

Then `make audit`, and every file that a crate copies from upstream's root:

```sh
S=third_party/solidcraft/src
find $S -name package-inputs.txt -exec grep -hv '^#' {} + | sort -u | while read -r f; do [ -e "$S/$f" ] || echo "PIN must keep $f"; done
```

## New fields

Each new field of something `rw-cad` writes out ([reading.md](reading.md), 4) gets the
value that means **"as before"**: `None`, `false`, an empty list, whatever makes NEW
behave as OLD did. It is not always the empty one: upstream sets some fields in designs
saved before, and `true` is then "as before". If you take the other value, show with
parts made both ways that nothing we read differs, and say so at the field, as for
`guessed_side_names` [v0.78.0]. So names and saved numbers do not depend on the release. A
new behaviour worth having is a change of its own, later. Look at the field's own comment,
its format note and what upstream gives a design from before. With all of them set the
first build, half an hour, compiled at once on both moves [v0.78.0], [v0.79.0]; each one
missed costs a try. To see that the code is formatted name our crates, `cargo fmt -p rw-cad
-p rw-cad-worker --check` in `cad/`: `--all` goes into the kernel's manifests and fails.

The same holds for a **lifted refusal**: where we refused and the kernel now answers,
keep refusing in `rw-cad` and let the test ask for that too. Whether users should get it
is the owner's question, for the report [v0.78.0].

A **new warning** stays an error unless upstream's diff shows that the result is still
the one asked for. Then it may join `HARMLESS`, and the report says so.

## Ported files

For each file of ours in `PORTED.toml` whose upstream file changed, go through the diff
and take over what mends something we have, with a test in
`cad/crates/rw-cad/tests/parts/`. Keep the
`// Ported from SolidCraft (MIT OR Apache-2.0) <path>` line true. Write down what you
did **not** follow and why, such as "about links our documents do not have"; that list
is part of the report [v0.78.0], [v0.79.0]. A mend of ours that stands without the new
kernel is a commit of its own.

[v0.78.0]: ../../../docs/dev/cad-kernel-bump-v0.78.0.md
[v0.79.0]: ../../../docs/dev/cad-kernel-bump-v0.79.0.md
