# SolidCraft, by pin

The kernel behind RocketWright's custom parts:
[SolidCraft](https://github.com/tangency-labs/solidcraft)'s kernel, sketch and
document crates (MIT OR Apache-2.0) over its B-rep kernel SolidCore
(Apache-2.0). Only the cargo workspace in `cad/` may depend on it, and what
that builds runs as a separate worker process.

| Path | What it is |
|---|---|
| `PIN` | the tag, commit and tree, the URL, and the paths the fetch keeps and drops |
| `patches/` | our changes, applied in order; each file opens with its reason |
| `PORTED.toml` | our files ported from upstream crates we do not build |
| `src/` | the fetched and patched source; ignored by git, never edit or commit it |
| `upstream/` | upstream's history between two releases, for moving the pin; ignored as well |

`make cad-fetch` (`scripts/cad/fetch.sh`) fills `src/` and does nothing when
`PIN` and `patches/` have not changed. It keeps the patches it applied in
`src/.patches/`, and `cad/` does not build when they are others than those in
`patches/`: the worker's name says which it has. `make cad-worker` then builds `cad/`;
the first build takes over an hour. To fetch from a mirror or a local clone,
set `RW_SOLIDCRAFT_GIT`; the commit and tree are checked all the same.

Three rules hold the layout together:

- **Nothing under upstream's `LICENSE-BRAND` is built.** It covers SolidCraft's
  name, mark and icons. The mark is in one file of the closure, which `PIN`
  drops and patch 0001 unlinks.
- **`cad/Cargo.lock` started as upstream's.** Every version in it is one
  upstream tests with.
- **Every file in `src/` has the same fixed date.** Cargo then trusts a
  `cad/target` restored from a cache, and cannot see a changed patch by itself:
  `fetch.sh` clears the fingerprints of the upstream crates whose files a new
  `PIN` or patch changed, or of all of them when it cannot tell. A patch to one
  crate took 18 to 23 minutes to compile on an Apple M4 that way. A CI cache of `cad/target` needs both in its key.

## Changing a patch

Copy the files you need from `src/` to two folders `a/` and `b/` outside the
repository, keeping their paths, and edit `b/`. Then, from the folder that
holds both:

    git diff --no-index --no-prefix a b

Put the output under a few lines of reason in `patches/NNNN-<name>.patch`, and
run `make cad-fetch`. Patches apply exactly, with no fuzz, and one that does
not is named. A patch that takes a file out quotes all of it: when the file
may not be in this repository, use a `drop=` line in `PIN` instead.

Upstream's tests are not fetched, so test a patch in `cad/`.

The patches are in the name a built part is kept under (`cad/identity.rs`), so with
another one every part is built again and compared once where it is opened. For a
change to our own code in `cad/` nothing does that by itself: see
`cad/RESULT_REVISION`.

## Moving the pin

First record what the old pin makes and fetch the reasons for what changed:
[docs/dev/cad-kernel-sync.md](../../docs/dev/cad-kernel-sync.md), which also says
what to do when a check fails. Go one release at a time.

1. In `PIN`, change `tag`, `commit` and `tree` together
   (`git rev-parse <tag>^{commit} <tag>^{tree}` in a clone).
2. `make cad-fetch`. A `keep` path that is gone, or a patch that no longer
   applies, stops it; fix `PIN` or remake the patch.
3. Set `cad/rust-toolchain.toml` to the version in upstream's
   `rust-toolchain.toml` (in `upstream/<old>..<new>/` once the range is fetched).
4. Copy `src/Cargo.lock` over `cad/Cargo.lock` and run `cargo metadata` in
   `cad/`: it drops what we do not use. A crate it cannot find is one the
   closure gained: add it to `PIN`. Compare the packages with the old lock: one
   from crates.io that is new needs its licence read, a row in `NOTICE.md` and,
   if it has a NOTICE file, that text in `LICENSES/`.
5. Check the closure: no `solidcraft-io` or `solidcraft-engine`, no network or
   cryptography crate, and only the licences `NOTICE.md` allows. Compare each
   crate's `package-inputs.txt` with the root files `PIN` keeps.
6. Look for new brand material: no row of `src/ATTRIBUTION.md` that names
   `LICENSE-BRAND` may be a file in `src/`.
7. Bring the files in `PORTED.toml` up to date, and the versions and licence
   texts in `NOTICE.md` and `LICENSES/`. The kernel's row there names its tag and
   commit, and a crate that only moved to another version has one as well.
8. `make cad-worker`, then `make cad-sync-gate`.
