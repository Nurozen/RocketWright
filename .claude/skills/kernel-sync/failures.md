# When something fails, and how to stop

The table of the gate's lines in
[docs/dev/cad-kernel-sync.md](../../../docs/dev/cad-kernel-sync.md#the-lines) says what
each line wants, and the gate prints the number behind it. Its folder has the logs:
`report.json`, `check-fast.log`, `cad-test.log`, `cad-e2e.log`, `judge/<part>.log`,
`evidence.json`.

## The old pin fails

Nothing of the new kernel is in it yet, so do not go on and do not repair a number. A
program missing on this machine (the judge needs uv's cache, Snapmaker Orca and
OpenSCAD: [tests/bar/cad/README.md](../../../tests/bar/cad/README.md)) is yours to fix.
For anything else find which side is off, and stop with that:

- `gold` fails and `agreement` passes: the kernel makes what it made when the evidence
  was written, and the gold data does not agree. Judge a gold file against its own
  numbers,
  `tests/bar/cad/judge.sh --gold sled --step tests/bar/cad/gold/lit-rocket/sled.step`,
  and look at `git log --oneline -- tests/bar/cad/gold`. Report both numbers. Change
  neither.
- `agreement` fails: this build of OLD does not repeat its own evidence.
- `workspace` fails: run the one test alone. A test that fails twice has failed.
  `ERR_PNPM_BAD_PM_VERSION` is this machine: `pnpm --dir app --version`, asked at the
  root, must be the `packageManager` of `app/package.json`. Put a `pnpm` that runs
  `corepack pnpm@<that version>` first in your `PATH`, and repeat `ONLY=workspace`.

## By line

| | First |
| --- | --- |
| the build | a field or item from the diff you missed. Collect all errors, look for the next ones in the diff, then build |
| `programs` | `make bin-plain cad-worker`. Nothing below it means anything |
| `rust`, `licence` | [moving.md](moving.md) |
| `size` | what the lock gained |
| `agreement`, `upgrade`, `gold`, `features`, `make cad-test` | the next section |
| `rebuild` | `make cad-sync-gate ONLY=rebuild` again when the machine is quieter. If the instructions say over 10 %, it is real |
| `workspace` | run the named test alone; then at OLD. A test that quotes the kernel's words: has the meaning changed, or only the words? |

A test that compares a result with one worked out by hand is right until you have shown,
by hand, that it is not.

## Which change did it

1. **Is it the kernel?** The old pair in `$W/old` and the new one on the same project.
   If both give the same, it is not.
2. The feature that made the part, and its notes in `$R/pending` and `commits.txt`. Make
   the smallest part that shows it ([small-parts.md](small-parts.md)); it narrows the
   search most.
3. Read the commit: `up show <commit>`. The report names it, so the diff must explain
   the number, its size and its direction, and not only touch the same file.
4. If two are possible, take one back and build.
   `up diff <commit> <commit>~1 -- <files that are in src/>` gives the patch; put it in
   `third_party/solidcraft/patches/0099-try.patch`, and remove it again after. It costs
   some 40 minutes and settles the question.

Then one of three:

- **`rw-cad` calls it wrongly.** Fix it there, back to step 4. Say why in the commit.
- **Upstream has a fault.** A small patch in `third_party/solidcraft/patches/` with its
  reason on top, a test, and a draft issue in `docs/dev/cad-upstream-gaps.md`. To take
  one condition back counts as small when random parts show that nothing is lost against
  OLD [v0.78.0]. If it is not small, or you are not sure: stop.
- **Upstream meant it.** Stop, also when the new number is better.

## The stop report

The pin stays at OLD. First keep what you did, then put the checkout back:

```sh
git status --short                      # only files of this step: name them below
git add -- <files>
git diff --cached --binary >"$W/$NEW-attempt.patch"
git restore --staged --worktree -- <files>      # puts them back, and removes the new ones
git status --short                      # nothing
git diff --stat "$BASE"                 # nothing but what step 1 committed
```

The worker in `target/` is then NEW's; `make cad-worker` makes OLD's again. Tell the
owner where the patch and the gate's folder are, as `/tmp` is emptied at a restart.

Write `docs/dev/cad-kernel-bump-$NEW.md`, titled "The CAD kernel stays at OLD: NEW
stopped", with all of:

1. **The verdict**, in the first two sentences: which lines of the gate failed, and why
   the pin stays.
2. **The upstream change**: commit, title, number of its pull request, the note's own
   words in a sentence, the file and function where the diff does it, and why you are
   sure that it is this one. If you are not, say that.
3. **The numbers**: for each part that failed, what was measured, before, after, the
   difference absolute and relative, the tolerance, and the size worked out by hand
   where there is one. Which of the two is nearer to it.
4. **Who would meet it**: the kinds of feature and sizes, and what a saved part of a
   user would say (`differs`, `cannot_build`, a lost name).
5. **What the owner would accept by saying yes**, in one sentence with the numbers in
   it. If a gold file, a test or a tolerance stands against it, say that a yes does not
   change that.
6. **One proposal**: a local patch (with the patch, or what it would do), staying on OLD
   (until when), or an upstream issue, drafted and not filed.
7. The list of expectations against what happened, and the lines of the gate that
   passed.

Check it as in step 10, commit it alone, and open a pull request that holds only the
report ([report.md](report.md#the-pull-request)). Then end, also if more releases were
asked for.

A stop because of the old pin has 1, 3, 6 and which side is off.

## After a yes

The owner has read the stop report and said yes to those numbers, to you. Put the
attempt back with `git apply`, and repeat from step 4. Then:

- the evidence file of NEW stands, and nothing else changes. The one of OLD stays as it
  is;
- run the whole gate twice: as it is, where only the accepted lines may fail and only
  with the accepted numbers, and with `AGAINST=$NEW`, where all must pass. Both go into
  the report;
- `gold`, `features` and `workspace` must pass in both. A yes does not reach them;
- the commit and the report quote the owner's words and the numbers.
