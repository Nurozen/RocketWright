# Bombadil campaign

`make bombadil-campaign` is one night of [Bombadil](environment.md#bombadil-make-bombadil)
runs against the checkout it is run from. The script
(`scripts/bombadil/campaign.ts`) makes every decision that does not need
judgment and prints a JSON verdict. Whatever schedules it, a person or an
agent, reads the verdict and acts on one field.

```sh
export RW_BOMBADIL_STATE=<a directory outside the checkout>
git fetch origin main && git reset --hard origin/main   # the caller syncs
make bombadil-campaign TIME_LIMIT=20m ARGS="--stop 05:00"
```

`ARGS` flags: `--stop HH:MM` (local time; no run starts unless it would be over
by then, and no replay starts in the last minute), `--max-runs N`,
`--spec FILE`, `--class ui|engine` (skip the diff). With neither a stop time
nor a run count, a UI change gets six runs.

## What a night does

1. If the state names an open fix pull request, asks `gh` for its state.
   Merged closes the finding. Closed without a merge puts the finding back in
   line. No answer from `gh` keeps the fix open.
2. Replays each waiting finding whose trace replayed before. One that now
   replays clean is closed. One that stops replaying stays queued on its logs.
3. Classifies `git diff --name-only <last tested>..HEAD`. A change under
   `app/apps/{web,desktop,server}`, `app/packages`, `schema`, `app/bombadil`,
   or `scripts/bombadil` spends the window. Any other change, or the first
   night, gets one run. A commit that was already tested gets none: the night
   still settles the open fix and rechecks waiting findings, then ends as
   `up-to-date`. `--class` forces a run on a tested commit.
4. Runs. Exit 1 (the harness) is retried once; two in a row end the night as
   `harness-failure`. The tested commit advances only when at least one
   exploration run finished and the harness held.
5. On exit 2 or 3, copies the run's trace and logs into
   `evidence/<night>-<n>/` and replays the trace up to three times (see
   Confirmation below).
6. Stops exploring once a confirmed finding has no fix open.

## The verdict

`last-result.json` in the state directory, also the last thing printed:

| `action` | The caller |
| --- | --- |
| `none` | Reports. |
| `up-to-date` | Reports. Nothing landed since the last tested commit. |
| `launch-fix` | Starts one fix from `fix.brief`, then runs `record-fix`. |
| `waiting` | Reports. A fix is open and confirmed findings are queued. |
| `harness-failure` | Reports the failure. It is not a bug in the app. |

`fix.brief` is the whole instruction for the fix: reproduce it (with
`make bombadil-replay` when `fix.reproducible`, from the logs otherwise), fix
the product without weakening the specification, add a regression test, and
finish with a clean 2 minute run. The regression test is required because a
trace stops replaying as soon as the UI it clicked through changes.

```sh
node scripts/bombadil/campaign.ts record-fix --signature <fix.signature> --thread <link>
node scripts/bombadil/campaign.ts record-fix --signature <fix.signature> --pr <url>
node scripts/bombadil/campaign.ts status --max-age-hours 26 --notify
```

`record-fix` marks the finding as handed, which is what stops the next night
from filing it again. It is safe while a night is running: both take a lock,
and the night keeps a fix that was recorded after it started. A finding that
is with a fix keeps the evidence the fix was given. `status` exits 1 unless a night finished within the age given and either ran
at least one exploration or was `up-to-date`. It reports `stale` (no night), `harness-failure`, or `idle` (a
night that finished but tested nothing, for example one that started too close
to its stop time). `--notify` raises a macOS notification in those cases. Run
it some time after the window to learn about a night that never started.

## Confirmation

Replaying is not a reliable test in this app. Bombadil replays the recorded
actions without the pauses of the original run. After a reload the page is
still connecting when the replay asks for the next click, that click is not on
screen yet, and Bombadil stops with `reproduction and original test diverged`
(exit 1). So a replay that fails to reproduce says little.

- Two replays that fail the same way: confirmed, and `reproducible`.
- A thrown error (`noUncaughtExceptions`, `noUnhandledPromiseRejections`), the
  error boundary (`noCrashScreen`), or a dead app (exit 3): confirmed on its
  own. The message and stack are in `bombadil.log`, and that is a defect
  whether or not the trace replays.
- The timing properties (`screenReturns`, `shellMounted`, `serverStaysUp`,
  `engineStaysUp`, `noStartupFailure`) can fail on a loaded machine. Without
  two matching replays they are a flake, until the same signature has been
  seen three times.

## Findings

A finding is keyed by a signature: the failed properties, plus a hash of the
error message for the two catch-all exception properties, or of how the app
died for exit 3. A second sighting of a signature adds to the count on the
existing finding, so a bug that is already with a fix is never filed again.
One fix is open at a time, and the oldest confirmed finding goes first.
Evidence of flakes and closed findings is pruned to the newest five
directories.

The decisions are in `scripts/bombadil/campaign-lib.ts` and tested in
`app/e2e/__tests__/bombadil-campaign.test.ts`.
