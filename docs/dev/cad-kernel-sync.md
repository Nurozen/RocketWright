# Moving the CAD kernel: the gate

Custom parts are built by a kernel that is pinned to one release
(`third_party/solidcraft/PIN`). `make cad-sync-gate` answers one question
about a checkout: is the product whole at the kernel it is pinned to? This page
is for whoever moves the pin, a person or an agent. An agent has the whole
procedure for one release as a skill, which points back here:
[`.claude/skills/kernel-sync/SKILL.md`](../../.claude/skills/kernel-sync/SKILL.md).
How to move the pin, file by file, is in
[`third_party/solidcraft/README.md`](../../third_party/solidcraft/README.md), and
what two moves came to is in [cad-kernel-bump-v0.78.0.md](cad-kernel-bump-v0.78.0.md)
and [cad-kernel-bump-v0.79.0.md](cad-kernel-bump-v0.79.0.md).

## Before the pin moves

At the old pin, with nothing else changed:

1. `make cad-pin-evidence`, and commit the file it writes
   (`tests/bar/cad/pins/<old tag>.json`). It has what the old kernel makes of
   every part under `fixtures/`, the part locks as it saved them, the worker's
   size and what a rebuild costs. The last two are only worth something from
   the machine the gate will run on.
2. `make cad-sync-gate AGAINST=<old tag>`, a rehearsal: the pin is held against
   itself and must pass. Without `AGAINST` the gate takes the evidence of the
   version before, if there is one. A line that fails now is not the new kernel's
   doing.
3. `scripts/cad/fetch.sh --range <old tag> <new tag>`. Upstream writes the
   reason for each changed result, and for each change of the file format, into
   a small file in a `pending/` folder, and deletes those files when it cuts a
   release. They are only in the commits between two tags. The command fetches
   those and writes `third_party/solidcraft/upstream/<old>..<new>/`: the
   reasons (`pending/`), the commits that touched what we use (`commits.txt`),
   and the difference (`files.txt`, `diff.patch`). `upstream/git` is the
   repository, for `git --git-dir=... log -p` on one of them; it has the
   commits between the two tags and no others. The first run
   takes minutes and 200 MB. It is upstream's work and stays out of our
   repository; git ignores the folder.
4. Read, and write down what you expect, before anything is built: the numbers
   and names that may move, what will not compile, what a patch or a ported file
   has to follow. What happens beside the list is what you did not understand.
   Besides `pending/`, read:
   - first what the release notes say got worse, under "refused in some cases, where
     <old> worked" and among the known problems. No line of the gate looks for it;
   - the release notes, which are on the release's page and not in the
     repository (`gh release view <new tag> --repo tangency-labs/solidcraft`).
     `pending/` has results that changed, not refusals that were lifted, and a test
     of ours may hold on to one. The list "could give a wrong part" is for step 4
     of the new pin;
   - the diff of `crates/doc/src/document.rs`: every new field of a struct that
     `rw-cad` writes out has to be set there. Give it the value that means "as
     before", and the first build, which takes half an hour, compiles;
   - the diff of each file in `PORTED.toml`.
5. Copy `rocketwright` and `rw-cad-worker` from `target/rw-plain/` to a folder
   outside the checkout. Later the two pairs, run on the same project, tell in a
   minute whether a difference is the kernel's.

## At the new pin

Look at the free disk first: `cad/target` grows to 7 GB and `target/` to 11. When
it is short, `target/debug` may go before the whole gate, which makes it again.
`cad/target` takes hours from nothing.

1. `make cad-sync-gate ONLY=programs,rust,licence,size,agreement,upgrade,rebuild,gold`.
   These take minutes once the worker is built and say whether the kernel still
   makes our parts.
2. `make cad-test`. The quick lines do not run the tests of `rw-cad`, and what
   fails there means another worker, 20 minutes, before the next step.
3. When both pass, `node scripts/fixtures/night-launch-lit.ts --rw
   target/rw-plain/rocketwright` for the fixtures, whose locks name the kernel,
   and then `make cad-pin-evidence` for the new pin's own file, beside the old
   one. In this order: the evidence has a copy of the locks. `make bar-cad-check`
   says whether the two fit. The test suites read both, so `workspace` fails
   without them.
4. The fixtures are five parts, and that none of them changed does not say that no part
   does. The move to v0.78.0 passed this gate whole and refused a third of the blends
   beside a pocket that v0.77.0 built right (now
   `patches/0004-upright-openings-together.patch`). Some hundred parts at random with the
   old programs and the new find such a loss, and no line here does. For each result the
   notes call wrong before, of a feature we have, make a small part with the old programs,
   copy the project without its `.rw/`, and run `rw part build` there with the new ones:
   it says `differs`, with the numbers. Hold the new number against the size that was
   asked for and not only against the old one. What is still wrong goes into
   [cad-upstream-gaps.md](cad-upstream-gaps.md), and all of it into the report.
5. `make cad-sync-gate`, whole. It still holds the product against the old
   version's evidence, its locks included, so step 3 hides nothing.
6. Commit, and write down what moved: the list from before against what happened,
   and what the `upgrade` line says of each part. Then bring
   [cad-upstream-gaps.md](cad-upstream-gaps.md) and the numbers in
   [cad-foundation.md](cad-foundation.md) up to the new pin.

## The lines

The gate builds the CLI and the worker, then tries every line, also after one
has failed, and prints each with pass or fail and the number behind it. It
changes nothing in the checkout. Logs, exported files and `report.json` are in
the folder it names. With the worker built it took 33 minutes on an Apple M4
that other builds shared, 26 of them for `workspace`; a new pin's worker takes
over an hour more.
`ONLY=<line>,<line>` runs some of them, which is quick to repeat and is not the
gate; `AGAINST=<tag>` names another evidence file than the version before.
`OUT=<folder>` puts the logs elsewhere. Keep that path short: in a long one a
project's socket has to go to another place, the gate does not find it, and
`rebuild` says "the project did not open".

| Line | Passes when | When it fails |
| --- | --- | --- |
| `programs` | the CLI and the worker were built from the `PIN`, the patches and the `cad/RESULT_REVISION` of this checkout (`cargo xtask cad-identity`) | Build them again. Nothing below means anything until this passes. It also lists the commits to our own code since the revision was raised: see below. |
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

When the cause is ours, in `cad/crates/`, and the new number is the right one, raise
`result_revision` in `cad/RESULT_REVISION` in the same commit, with a line that says
what changed. A moved pin and a changed patch are seen by themselves; our own code is
not, and a project would go on with what an older build made of its parts. The five
fixture parts do not show every change, so the line `programs` lists the commits to
our code since the last raise. Go through them: a name, a refusal or a mesh that comes
out as another is a change as well.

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

Hold a time of `make cad-bench` against the old programs the same way: run in
turn with the new ones, on the same machine in the same hour (`RW_BIN` and
`RW_CAD_WORKER` name them to `scripts/cad/bench.py`), not against a number in a
page from a quiet day.

## Changing the gate

`scripts/bar/cad-sync-gate.ts` is the gate, and
`app/e2e/__tests__/cad-sync-gate.test.ts` has its quick tests.
`node scripts/bar/cad-sync-gate-selftest.ts --rw target/rw-plain/rocketwright
--cad-log <gate folder>/cad-test.log` plants one fault for each line in a copy of
the checkout and shows that the line fails on it, and on nothing else. Run it
after changing the gate.
