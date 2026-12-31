# Moving the CAD kernel: the gate

Custom parts are built by a kernel that is pinned to one release
(`third_party/solidcraft/PIN`). `make cad-sync-gate` answers one question
about a checkout: is the product whole at the kernel it is pinned to? This page
is for whoever moves the pin, a person or an agent. How to move it, file by
file, is in [`third_party/solidcraft/README.md`](../../third_party/solidcraft/README.md).

## Before the pin moves

At the old pin, with nothing else changed:

1. `make cad-pin-evidence`, and commit the file it writes
   (`tests/bar/cad/pins/<old tag>.json`). It has what the old kernel makes of
   every part under `fixtures/`, the part locks as it saved them, the worker's
   size and what a rebuild costs. The last two are only worth something from
   the machine the gate will run on.
2. `make cad-sync-gate`. With no older evidence, or right after step 1, it is a
   rehearsal: the pin is held against itself and must pass. A line that fails
   now is not the new kernel's doing.
3. `scripts/cad/fetch.sh --range <old tag> <new tag>`. Upstream writes the
   reason for each changed result, and for each change of the file format, into
   a small file in a `pending/` folder, and deletes those files when it cuts a
   release. They are only in the commits between two tags. The command fetches
   those and writes `third_party/solidcraft/upstream/<old>..<new>/`: the
   reasons (`pending/`), the commits that touched what we use (`commits.txt`),
   and the difference (`files.txt`, `diff.patch`). `upstream/git` is the
   repository, for `git --git-dir=... log -p` on one of them. The first run
   takes minutes and 200 MB. It is upstream's work and stays out of our
   repository; git ignores the folder.

## At the new pin

1. `make cad-sync-gate ONLY=programs,rust,licence,size,agreement,upgrade,rebuild,gold`.
   These take minutes once the worker is built and say whether the kernel still
   makes our parts.
2. When they pass, `make cad-pin-evidence` for the new pin's own file, beside
   the old one, and `node scripts/fixtures/night-launch-lit.ts --rw
   target/rw-plain/rocketwright` for the fixtures, whose locks name the kernel.
   The test suites read both, so `workspace` fails without them.
3. `make cad-sync-gate`, whole. It still holds the product against the old
   version's evidence, its locks included, so step 2 hides nothing.

## The lines

The gate builds the CLI and the worker, then tries every line, also after one
has failed, and prints each with pass or fail and the number behind it. It
changes nothing in the checkout. Logs, exported files and `report.json` are in
the folder it names. With the worker built it took 33 minutes on an Apple M4
that other builds shared, 26 of them for `workspace`; a new pin's worker takes
over an hour more.
`ONLY=<line>,<line>` runs some of them, which is quick to repeat and is not the
gate; `AGAINST=<tag>` names another evidence file than the version before.

| Line | Passes when | When it fails |
| --- | --- | --- |
| `programs` | the CLI and the worker were built for the commit in `PIN` | Build them again. Nothing below means anything until this passes. |
| `rust` | both `rust-toolchain.toml` files are at least the kernel's `rust-version`, and `cad/`'s is the one upstream builds with (known once the range is fetched) | Set the version the message names. |
| `licence` | `cargo xtask audit` finds nothing on licences, kernel names outside `cad/`, banned packages or `NOTICE.md`, and no file that upstream lists under `LICENSE-BRAND` is in `src/` | A new package: read its licence. A brand file: a `drop=` line in `PIN`, and a patch if something names it. |
| `size` | the worker is at most 10 % bigger | Look at what the closure gained (`cad/Cargo.lock`). |
| `agreement` | each fixture part has the same bodies and names, its volume to 1e-7 of itself, its centre and box to 1e-4 mm | See below. |
| `upgrade` | the fixture projects, with the rows the old kernel saved, open, are built again, are found to agree, and keep their rows | The same cause as `agreement`, as a user would meet it. `cannot_build` is worse than `differs`: such a part has no way on. |
| `rebuild` | changing the sled's length costs the worker at most 10 % more | See Timing. |
| `gold` | the twelve gold parts and variants, made from their part documents and exported as STEP, STL and 3MF, pass the judge; a check it skips counts as failed | `judge/<part>.log` has every check. A STEP line is the kernel's shape, an STL or 3MF line may be our mesher (`rw-cad`). |
| `workspace` | `make check-fast`, `make cad-test` and `make cad-e2e` pass | The end of the log is in the output. Some tests have a time to keep and miss it on a busy machine, so there the checks are tried up to three times; a test that fails twice has failed, and the line names each that failed before it passed. |
| `features` | every kind of feature has a row in [cad-features.md](cad-features.md), and each test named there ran and passed | A kind upstream changed: its closed form is worked out by hand, so the test is right until shown otherwise. |

## When the numbers differ

Upstream changes results on purpose, hundreds of times in a release (v0.78.0
deleted 313 such notes). So a failure of
`agreement`, `upgrade`, `gold` or `features` is first a question: which change
did it? Look for the part's feature in `pending/` (`blend` is fillets and
chamfers, `make` extrudes and revolves, `boolean`, `offset`, `split`, `sketch`),
then in `commits.txt`, and confirm it in the diff. Then one of:

- the fault is in how `rw-cad` calls the kernel: fix it there;
- upstream has a fault: a patch in `third_party/solidcraft/patches/`, or stay on
  the old pin, and draft an issue as text for the owner to file;
- upstream meant it, and the new number may well be better: stop, and write down
  the change, the old and the new number and what it would mean for saved parts.
  The owner decides. Yes means the new evidence file stands and nothing else
  changes.

Never change a gold file, a test, a tolerance or an old evidence file to get
through. A gold number that looks wrong is a stop as well: say so and leave it.

Names decide what a user's fillet or mount holds on to after an edit. A lost or
renamed one is as bad as a wrong volume, although the part looks the same.

## Timing

A time by the clock says nothing here: the machine is shared. The gate takes
the processor time of the worker's process, the least of six rebuilds and up to
eighteen when it is too long. That still moves: with a load of 30 on ten cores
the same worker needed a third more than with a load of 12. So the evidence and
the gate both say how loaded the machine was, and when either was (a load
average over half the cores), the count of instructions decides, which stayed
within 3 %. The system gives that count on macOS only. On Linux run it on an idle
machine. Size and time are compared with the same system and processor only.

## Changing the gate

`scripts/bar/cad-sync-gate.ts` is the gate, and
`app/e2e/__tests__/cad-sync-gate.test.ts` has its quick tests.
`node scripts/bar/cad-sync-gate-selftest.ts --rw target/rw-plain/rocketwright
--cad-log <gate folder>/cad-test.log` plants one fault for each line in a copy of
the checkout and shows that the line fails on it, and on nothing else. Run it
after changing the gate.
