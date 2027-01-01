# The report, the commits and the pull request

## The report of a step that passed

`docs/dev/cad-kernel-bump-$NEW.md`, for the next person who moves the pin. Keep it to
what a reader cannot find in the diff, in plain language, with units. The two write-ups
of earlier moves beside it are the pattern. Its outline:

1. **The verdict** in three sentences: one release forward, what changed for a part,
   what had to follow. Then a table of before and after: pin, worker's size,
   instructions of a rebuild, packages.
2. **What changed upstream**, only what mattered here: how many notes of which family,
   then each change with its commit.
3. **Expected, and what happened.** `$W/expected.md` as it was before the build, each
   line with its outcome. What was missed is marked as missed. This is the part that
   makes the next move better.
4. **What followed, and how**: fields, packages, patches, ported files; and what was not
   followed, with the reason.
5. **The gate**: the evidence it was held against, then its ten lines with result,
   number and time, the minutes and the load. From `report.json`.
6. **The upgrade report**: each saved part of the fixtures and what its row said; then
   the small parts of step 7, with old number, new number and the size asked for. Say
   what a user meets.
7. **The gaps, looked at again**: which were tried and which only read.
8. **Times**, and the load they were taken at.
9. **Decisions for the owner**: refusals kept, warnings passed on, anything you were not
   sure of.
10. **What this skill did not say.**

Say "not measured" where you did not measure. Compare times only with the old programs
run in turn with the new on the same machine in the same hour, never with a number on a
page [v0.78.0].

## The other pages

- `docs/dev/cad-foundation.md`: the version in its first lines, the worker's size, the
  memory and the digests from `make cad-bench ONLY=size,memory,bytes`. A time budget
  only if you measured it on a quiet machine. Otherwise leave it, as it names its pin.
- `docs/dev/cad-upstream-gaps.md`: the version, closed gaps out, new ones in, each with
  a draft issue.
- `docs/dev/cad-kernel-sync.md`: the write-up in its first paragraph, and what the page
  had wrong.
- This skill, where it was wrong or silent, if the checkout tracks it.

Never put a prompt or an expected value of `tests/bar/cad/agent-tasks/` into any of
them; `check_heldout.py` looks.

## Commits

Conventional titles in plain language; the body says the problem and then the change,
and ends with your model and harness. By path, never `git add -A`.

| Commit | Has |
| --- | --- |
| `build(cad): move the kernel to SolidCraft vX.Y.Z` | `PIN`, patches, `cad/`, `NOTICE.md`, `LICENSES/`, the two part locks, `tests/bar/cad/pins/vX.Y.Z.json`. The body says what moved in the fixture parts, or that nothing did, and that the whole gate passed against which evidence |
| `fix(cad): ...` | a mend of ours that stands without the new kernel, with its test |
| `docs(cad): write down the move to SolidCraft vX.Y.Z` | the report and the other pages |

Only documents may change after the gate has passed. Anything else means the whole gate
again. `git status --short` must be empty at the end.

## The pull request

One for each step, with the report as its description.
[CONTRIBUTING.md](../../../CONTRIBUTING.md) and `.github/pull_request_template.md` say
what else it needs: put its "Scope and approval" and "Clean room" sections after the
report, and your model and harness last.

```sh
git push -u origin "cad/kernel-$NEW"
gh pr create --base "$BASE" --head "cad/kernel-$NEW" --title "build(cad): move the kernel to SolidCraft $NEW" --body-file "$W/pr.md"
```

- In the description put upstream's numbers in backticks, as in `#43664`, or GitHub
  links them to ours. Take no `@name` over from its notes: it would notify that person.
- A stop has the title `docs(cad): SolidCraft vX.Y.Z stopped, the kernel stays`.
- Push this branch and no other. If its base is not on the remote, or you were told not
  to push, or have no access, leave the branch ready and hand over `$W/pr.md` and these
  two commands.
- Do not merge, and do not turn on automatic merging. CI builds the kernel on both
  systems and takes longer than usual at a new pin. Report a failure there as one of the
  gate: a result that differs only on Linux is a stop.

Tell whoever asked: passed or stopped, the branch, the pull request, what changed for a
user's parts, and the decisions that wait for the owner.

[v0.78.0]: ../../../docs/dev/cad-kernel-bump-v0.78.0.md
