# CAD bar: judge, gold parts and agent tasks

Tools that decide whether a part RocketWright made is the right part. They read the exported files with
OpenCascade, Snapmaker Orca and OpenSCAD, never with RocketWright's own code.

| File | What it is |
|---|---|
| `judge.sh` | The one entry point. Its header lists every mode. |
| `judge_part.py` | Compares a STEP, STL or 3MF with a gold part. Tolerances are the constants at its top. |
| `judge_task.py` | Judges the STEP made for one agent task and prints JSON. |
| `step_faces.py` | Where the flat faces of a STEP file are and which way they face, as JSON. The scorer of the whole brief asks it which faces give off light. |
| `selftest.py`, `judge-selftest.txt` | Proves the judge passes what is right and fails what is wrong; the record of the last run. |
| `gold/lit-rocket/` | The reference parts, their variants and `metrics.json`, which holds the numbers compared with. See its README. |
| `make_metrics.py`, `coarsen_meshes.py` | Rebuild `metrics.json`; make the gold STL files from the STEP files. |
| `gold_meshes.py` | Remakes the gold meshes that are committed, with RocketWright's own CAD worker. |
| `control/` | The scripts that make the files the judge must fail, and three curved solids with a good and a far too dense mesh each. See its README. |
| `lit-rocket/` | The build brief given to the agent, and a build from it that shares nothing with the gold files. |
| `agent-tasks/` | The held-out tasks (below), their expected values, and shapes that solve them for the self-test. |
| `evals/` | Our own authoring cases, replayed with no model (below). |
| `check_heldout.py` | Fails when a task's prompt, expected value or shape has leaked. |
| `interaction-checklist.md` | The behaviours the Parts workspace must show, K01 to K30. |
| `checklist-map.json` | For each of those, the one step that builds the last control it needs and asserts it whole. `app/e2e/__tests__/checklist-map.test.ts` checks it. |
| `requirements.txt` | The pinned Python packages. |

## Run

From the repository root:

```sh
tests/bar/cad/judge.sh --gold sled --step sled.step --stl sled.stl --threemf sled.3mf
tests/bar/cad/judge.sh --against bend.step --stl bend.stl   # the mesh of a part that has no gold one
tests/bar/cad/judge.sh --task T02 --step ring.step --edit-step ring-edited.step
tests/bar/cad/judge.sh --eval wedge --step wedge.step --edit-step wedge-edited.step
tests/bar/cad/judge.sh --faces strip.step --at '[[8.3, 0, 1.3]]'   # no verdict: its flat faces, and which the point is on
tests/bar/cad/judge.sh --selftest          # about 5 minutes on an idle machine; must pass before any bar run
python3 tests/bar/cad/check_heldout.py     # and with --selftest, to see it catch planted leaks
```

Exit status is 0 for a pass, 1 for a fail and 2 when the judge could not run. `--task` and `--eval` print one JSON object on
standard output, with an overall `verdict` and one entry in `conditions` for each pass condition of
`agent-tasks/tasks.md` that a file can answer; `left_to_harness` numbers the rest. The lines for people go to standard
error. A T task needs `--edit-step`: without a readable one condition 4 fails and the others are still reported.

The control files and the gold STL files (all but `led.stl`) are not committed. `--selftest` makes them in a temporary
folder at its start and deletes them at its end; `--metrics` does the same for the STL files. To look at them, run
`judge.sh --controls <folder>` or `judge.sh --coarsen <folder>`. After changing how the CAD worker meshes, run
`judge.sh --gold-meshes`, `--metrics` and the self-test, and commit what they write.

A mesh may have 2.5 times the triangles its solid needs at 0.02 mm (`needed_triangles` in `judge_part.py`, from the exact
faces) and a tenth of its corners idle. The gold parts have only planes and cylinders, so the
self-test tries this on a cone, a bend, a round rim and a square drawn into a circle too.

After changing the judge, run the self-test and commit its output as `judge-selftest.txt`.

## The agent tasks are held out

They measure the agent on work it has not seen. Do not copy a prompt or an expected value from `agent-tasks/` into
the agent briefing, the tool descriptions, the documentation or the eval suite. `check_heldout.py` looks for that in
the folders its `PLACES` names, and for an eval case that is the same solid; `make docs-check` runs it. A new place an
agent reads from has to be added there.

## The eval suite

`evals/` is ours to look at, to tune against and to add to: when an agent fails in a way a prompt, a tool description or
an error message could have prevented, the failure becomes a case. `make_evals.py` writes every file there. A case in
`cases/` has a prompt, the calls that solve it and what the agent would say; `expected.json` has the closed-form numbers,
in the form of `agent-tasks/expected.json`. Two cases start from a part that is there already (`seed`).
`make bar-cad` sends the calls through the bar's gateway to the real tools and scores the result; `make bar-cad-live` has
a model do the work. To add a case, write it in `make_evals.py`, run that, then `make bar-cad ONLY=<id>` with a CAD worker,
and `check_heldout.py`. Take a shape of its own, and no name, size or wording from `agent-tasks/`.

## Dependencies

- Python 3.14.2 with `cadquery-ocp` 8.0.1.1.0 (OpenCascade 8.0.1), `numpy` 2.5.5 and the rest of `requirements.txt`, all
  exact. `judge.sh` runs them through [uv](https://docs.astral.sh/uv/) offline, so fill uv's cache once on a new machine:
  `uv run --no-project --python 3.14.2 --with-requirements tests/bar/cad/requirements.txt python -c "import OCP"`.
  To move the pin, change `requirements.txt` and `judge.sh`, then run `--metrics` and the self-test and look at what moved.
- Snapmaker Orca and OpenSCAD, found at their usual macOS places or through `SLICER` and `OPENSCAD`. The recorded
  self-test used Orca 2.4.0 and OpenSCAD 2026.09.03. A mesh check whose program is missing is reported as `SKIPPED`.
