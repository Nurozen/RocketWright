# Visual bar tooling (B1)

The visual bar (spec B1) compares app captures with the six concept exemplars.
Its spec lives as data in `tests/bar/`; the scripts live in `app/e2e/`.

The reference images are maintainer-only and not in this repository: the
concept exemplar PNGs (`$RW_BAR_EXEMPLARS`), the approved embedded-chat mockup
and no-regression captures (`$RW_BAR_EMBED_ASSETS`), and the concept notes the
`source` fields in `tests/bar/` cite (`concepts.md`). In the maintainers'
workspace the scripts find them in a gitignored `artifacts/` directory above
the repo and write their reports under `artifacts/reviews/rocketwright_bar/`;
elsewhere reports go to `target/bar/`. Without the images, `bar:calibrate`,
`bar:packet`, and the visual captures stop with a message naming the variable;
`bar:typecheck`, `bar:test`, and `bar:lint-checklists` (part of
`make check`) need none of them.

| File | Contents |
|---|---|
| `tests/bar/tokens.json` | concepts.md §2 colour tokens (`value` + `accept` references), typography roles, spacing, layout fractions, forbidden list, DOM `bindings`, and per-page image `probes` |
| `tests/bar/regions.json` | Region selectors (`[data-rw-region=…]`) and per-page exemplar rects with the dimensions checked at ±5% |
| `tests/bar/checklists/NN.json` | Page checklists: items `{id, kind, testid, milestone, source, text, level}`. Validated by a non-builder critic and frozen at BC0 (M1.15b, `FROZEN.sha256`); later changes need a D-row |
| `tests/bar/critic-prompt.md` | Critic instructions; quotes S:169 allowed deviations verbatim, C§2 forbidden, C§6 defects |
| `tests/bar/art-numbers.txt`, `art-defects.json` | Illustrative art values and C§6 defect patterns that no checklist item may contain |

Commands (from `app/`):

- `pnpm bar:calibrate` runs the token script in image mode on the exemplar PNGs (`$RW_BAR_EXEMPLARS`). The exemplars must pass their own tables. When the art and a table disagree, fix the probe or add the measured value to the token's `accept` list with a note.
- `pnpm bar:tokens --image <png> --page NN [--out report.json]` scores a PNG capture (1536×1024, DPR 1).
- `measureDom(page, "NN")` from `e2e/visual-tokens.ts` scores the live DOM through any Playwright-compatible `page.evaluate`: computed colours of bound elements (CIEDE2000, pass at ΔE ≤ 3), region bounding boxes (±5%), and font sizes (reported, not gating).
- `pnpm bar:lint-checklists` validates the checklists, rejects art numbers and C§6 defects, checks the critic prompt, and verifies `FROZEN.sha256`. Every commit after the freeze commit that touches `tests/bar/checklists/` must cite a plan D-row (`D<n>`) in its message (D23). To change a frozen checklist: edit it, run `pnpm bar:lint-checklists --freeze`, and commit with the D-row id. It first plants defect items and fails unless they are caught.
- `pnpm bar:packet --page NN --capture <png> --tokens <report>` builds the critic packet (exemplar, capture, reports, checklist, prompt, manifest). It refuses clean-room-restricted input paths. Pages 01 and 06 also carry `mockup.png` (the approved embedded-chat mockup) and `current.png` (the page's no-regression capture) from `$RW_BAR_EMBED_ASSETS`; the manifest's `references` names each image's source and the region it governs (D23, `PAGE_REFERENCES` in `e2e/bar/packet.ts`).
- With the Lecturn embed as the pane (D31), `measureDom` takes the embed as a second page: bindings, typography roles and regions with an `embed` selector in `tokens.json` / `regions.json` are read in the embed's webContents (Lecturn's own `data-*` and test-id hooks), offset by the `agent.embed` rect, against the page's `embed` rects (the approved mockup's composer box). `paneProbes` are located there and sampled from the composite capture (`measurePanePixels`); `pane pane-background` (the embed must paint `bg/canvas`) is a shell row. The desktop passes the guest as `embed` to the `--measure` module once `lecturn/ready` arrived and calls its `measureCapture` export on the composite PNG.

### Live captures (`make bar-visual PAGES=01,02,03,04`)

One command per round: it builds the sidecar (no doubles) and the web bundle, then for each page writes
`dist/bar-visual/<page>/{capture.png,tokens.json,regions.json,drive.json,report.txt}` and the critic packet in `packet/`.

- A page with a capture script, `app/e2e/capture/pages/<NN>.ts` (01-04), runs the real app on the live sidecar. The script works on a freshly seeded research vehicle (`fixtures/research-vehicle/seed.sh`, M1.55: history steps 01-04, Rev 07, real runs), as `/tmp/<x>/Research vehicle`. It runs in the desktop hidden window (`--project … --drive <script>`, `RW_TEST_HOOKS=1`, 1536×1024 at DPR 1). Pages without a script capture the static shell.
- A capture script is a desktop `--drive` module that receives `{page, rpcUrl, serverUrl, guest}`. It reaches window state only through the `app_*` broker hooks (`test.call`, I12) and ordinary product RPC such as `sim.run`. It waits on the page's own DOM attributes, not on timers. `guest()` reads the mounted Lecturn pane: its main frame and its MCP Apps card frames, through Electron's frame API (never a second debugger).
- Pages 02-05 with the embed import their bundle (`seedEmbedThreads` in `capture/embed.ts`, which calls `hooks.seedBundle`) and wait until the guest shows the thread; no live turn.
- Canned chats live in `app/e2e/fixtures/threads/<NN>.json` (one entry per thread, in order; messages may carry `mentions`, tool `steps`, and result `cards`). `app/e2e/fixtures/convert-threads.ts` turns them into the Lecturn bundles `tests/fixtures/lecturn/<NN>.bundle.json`, which the capture scripts import with `app_seed_thread {bundle}`; the window opens the last thread in the embedded pane. (B17 removed the old chat that stored them in `.rw/threads/`.)
- With the Lecturn embed as the pane (B13), the same chats are Lecturn thread bundles, `tests/fixtures/lecturn/<NN>.bundle.json`. Regenerate them with `node app/e2e/fixtures/convert-threads.ts` after editing a thread fixture, `step-card.html` or `run-card.html`; `--check` (and `bar:test`) fails on drift. A bundle's project is the `{workspaceRoot}` / `{projectName}` template, its timestamps are relative to `FIXTURE_CLOCK`, and a run card's run is `{runId:<sim>}` (a fixture card `{kind: "run", ref: "rw:sim/<sim>"}`, B14). `app_seed_thread {bundle}` substitutes them (the sim's complete run in the seeded project) and imports the bundle through the app's Lecturn connection, then the window opens the last thread.
  - Each tool row is the item a live call leaves (`app/e2e/fixtures/lecturn-live/tool-items.json`, a live scripted turn's rows; `lecturn-fixtures.test.ts` compares the field sets): `toolName` `lecturn.rw_<tool>`, title `rw_<tool>`, the app `toolSource`, and the CallToolResult with `_meta["lecturn/summary"]` (the only `lecturn/*` key pin16 keeps) as output (a card tool's: `structuredContent: { lecturnMcpApp, result }`). A step's `card` (`{kind, ref, title}`) is that call's card and must be a card the tool draws (`TOOL_CARDS`; step and run cards only, a render card has no stored picture).
  - Lecturn imports a bundle as run-less history and never keeps an imported turn open: card-less rows next to each other fold into one "Used RocketWright integration" row, and the agent's text between calls goes behind a turn fold. Keep the opened turn's rows apart with card rows; `pane-budget.test.ts` fails a shown turn that folds or does not fit (sizes measured in the CP-W1 r3 captures).
- Imported history is settled, so the run card, the pending approval and the composer chip of pages 01 and 06 come from live scenarios, `app/e2e/fixtures/scripted/visual-0{1,6}.json`. They are run by Lecturn's scripted provider in Supervised, with an admin session acting as the user and approving the scenario's first `approve` app approvals. The host then inserts the scenario's mention. Before the capture, `capture/pane-checks.ts` asserts in the guest that the run card reports complete in its narrow form with a charted series, that one app approval card shows Decline and Approve, that the strip holds the `rw:c/fins` chip, that the composer shows Supervised, and that no thread switcher is rendered. A failed check aborts the capture. `visual.ts` gives every page its own temp `LECTURN_HOME` and `RW_LECTURN_BASE_DIR` with the scripted provider on.
- Step result cards (`kind: "step"`) point at real seeded steps; `e2e/__tests__/capture.test.ts` checks each ref and title against `seed.expected.json`.
- 01: "Fin revision" then "Assembly review" are seeded; "Assembly review" is open with its step card bound to step 02, Recovery bay is selected, explode is 0.6, and the view is Iso.
- 04: the seeded runs (Baseline and Higher altitude Complete, Fin revision Outdated, Recovery test Not run) are waited for, Baseline and Higher altitude are overlaid, and "Flight comparison" is open. A run not in its seeded state is listed under `pending runs` and never faked.

UI contract for builders: shell regions carry `data-rw-region` with the names in `regions.json`; elements named by checklist `testid`s and token `bindings` carry `data-testid`. The active header tab draws its underline as `border-bottom-color`, and selected rows set `aria-selected="true"`.

### Surface captures (`make bar-visual SURFACES=s-welcome,s-new-project`)

New surfaces of the usability pass (Welcome, New project, the project menu, Add part, the context menu, Check issues, Simulation conditions and the liquid editor) have no concept art, token tables or checklists. Their spec is `tests/bar/surfaces.json`, separate from the frozen checklists; ids are `s-*`, a key type of their own beside page ids.

- `SURFACES=` takes any of the twenty-one ids, each with a capture script in `app/e2e/capture/surfaces/<id>.ts`. An id with no script is reported as not built, nothing is captured for it, and the run exits 3 (a failed capture, or a run that wrote no `capture.png`, exits 1).
- `node app/e2e/bar/visual.ts --surfaces <id> --size 1280x800`, with the recipe's environment, captures a surface in a smaller window, into `dist/bar-visual/<id>-1280x800/` and with no critic packet.
- Each capture runs the real app at 1536×1024 with a seeded profile (`RW_SEEDED_PROFILE`, holding three Recents, one missing) and a frozen clock (`--freeze-clock`). A zero-project surface boots with `--zero-project`; a project surface opens the sample rocket with `--project`, or the project its `seed` in `surfaces.json` writes before launch (a copy of a fixture with `model_patch` ops applied). Captures run with no test hooks (`RW_TEST_HOOKS` stays off, so the `app_*` hooks and `Hooks.open` are unavailable): a state that needs a changed model is seeded on disk, not patched from the drive. Recent omits projects open in the window, so the seeded entries are never the project at boot. A seed with no `ops` opens the fixture as it is: no `model_patch`, so no recorded step.
- Native save and folder dialogs in a capture answer into a hidden save folder (`<scratch>/Documents/Exports`, passed as desktop's `--hidden-save-dir`) instead of cancelling; drive scripts find it as `RW_BAR_SAVE_DIR` and can read the files an export wrote.
- A surface's script reaches its state by clicking visible controls (`s-welcome`: none; `s-new-project`: New project; `s-project-menu`: the header's project control; `s-context-menu`: a right-click on a nested row of the Components tree; `s-check-issues`: Check model, on a seeded copy of `research-vehicle` with one injected fit error and the vehicle's own warnings, since a clean rocket has no issues to show; `s-sim-conditions`: a never-flown sim's row on Results; `s-liquid-editor`: Propulsion, then Properties, then Thrust's spinner, so the page reads Modified). Every check in a script throws, so a state not reached fails the capture.
- Measurement is readiness plus overlay presence instead of a token table (`measureSurface`). The agent pane has three cases, found at capture time: absent, a visible guest (composited as on any page), or an overlay over the pane, which waits for the page's `agent.embed-snapshot` and skips the guest blit. The expected case for a surface is in `surfaces.json`; a mismatch fails the capture.
- Output is `dist/bar-visual/<surface>/{capture.png,manifest.json,probe.json,drive.json,report.txt}` and a critic packet in `packet/` (`capture.png`, `mockup.png`, `existing.png`, `checks.json`, `critic-prompt.md`, `manifest.json`). The surface-level `manifest.json` names the commit (`git rev-parse HEAD`), the surface, the sidecar kind and the capture's sha256; the component-export gate reads it. The prompt is the surface's `prompt` file in `tests/bar/` (default `surface-critic-prompt.md`). Critics tick `checks` before judging, and mockup copy, numbers and pixel positions are direction only.
- The mockups and existing-page captures are maintainer-only and come from `$RW_USABILITY_BAR` (default `artifacts/features/rocketwright-usability/bar`); they stay out of the repository, and the copies in `packet/` stay under the gitignored `dist/`.

#### Component export surfaces

Seven surfaces cover part export: `s-fab-bed`, `s-fab-step`, `s-fab-outline`, `s-fab-files`, `s-fab-warning` and `s-fab-result` on Design's Fabricate tab, and `s-quick-export`, the tree menu's Quick export flyout on Assembly. Each opens a copy of `fixtures/printable-kit` unchanged and starts on Assembly (`BAR_SURFACES` in `app/apps/web/src/shell/model.ts`); the `s-fab-*` drives open Fabricate by its tab. Their packets carry `tests/bar/fabricate-critic-prompt.md`, which asks critics to read back every file and size and lists where the mockups depart from the build. The test ids and `data-state` attributes the drives wait on are the `ready` and `overlay` selectors in `surfaces.json`.

- **Sidecar.** A surface's `sidecar` is `step` (built with the STEP backend) or `plain`; every one is `step` but `s-fab-outline`, which shows STEP disabled with its reason. Before launch the tooling reads `<bin> --version` (`(features: …step…)` means `step`) and refuses a mismatch. A `step` surface takes `RW_SIDECAR_STEP_BIN` and a `plain` one `RW_SIDECAR_PLAIN_BIN` when set, else `RW_SIDECAR_BIN`, so one run can capture both kinds.
- **No STEP build.** `RW_BAR_NO_STEP=1` lets every `step` surface but `s-fab-step` run on the plain build. The packet's prompt then states the known difference (the disabled STEP row), the manifest records `sidecar: "plain"` and `no_step: true`, and `s-fab-step` is reported unmet; the run exits 3, as for a surface that is not built.
- **Mockups.** Stage a folder for `RW_USABILITY_BAR` with the seven chosen mockups in `mockups/` under the names in `surfaces.json` (`04-print-bed.png` to `10-tree-shortcut.png`) and `existing/design-assembly.png`.
- **Result.** `s-fab-result` replays the `s-fab-files` export into the hidden save folder and fails unless every Written row matches a file there by name and bytes.

#### Parts surfaces

Six surfaces cover custom parts: `s-parts-studio`, `s-parts-sketch`, `s-parts-fillet` and `s-parts-agent` on Design's Parts tab, `s-assembly-custom` and `s-assembly-night` on Assembly. Each surface's drive is added with the step that builds what it shows; until then the id is reported as not built.

- **Seed.** All six start from a copy of `fixtures/night-launch-lit` (`scripts/fixtures/night-launch-lit.ts`). `parts: true` has every custom part built before the window opens: the fixture carries their numbers and not their shapes. `steps` are recorded calls made before launch, each with an `author`: `person` calls go in as the app's own, `agent` calls as a bound thread's, so History shows both. A refused call fails the seed (`app/e2e/bar/seed-steps.ts`).
- **CAD worker.** Parts are built by the worker the sidecar finds (`RW_CAD_WORKER` chooses one). With the stand-in, every body is a small cube: the capture proves the page, not the shape, and the packet says so.
- **References.** A surface with `bar: "cad"` takes its images from `$RW_CAD_BAR` (default `artifacts/features/cad-suite/bar`; maintainer-only, never committed). Its packet adds `existing-2.png`, one `reference-<n>.png` for each named reference, and `references.md` with each reference's description. A file the entry names that is missing fails the packet.
- **Threads.** A surface with a `thread` opens on seeded chats. Its launch sets `RW_TEST_SEED_THREADS=1`, which turns on the one hook that imports a thread bundle (`Hooks.seedOnly`); the other test hooks stay off.
- **Earlier parts.** `seed.earlier` (`{part, upTo}`) opens the fixture's part as it was up to one of its features, and a step's `restore` names the features and parameters it makes again; the ops are read from the fixture, not written twice (`e2e/bar/earlier.ts`). `s-parts-studio` uses it, so its history has the steps its canned thread tells of.
- **Canned threads.** The `part_edit` cards of `s-parts-studio` and `s-parts-agent` carry the seeded steps' numbers and names. Their drives compare each card with the recorded step (`openTold`) and throw when they differ, except the volumes the stand-in makes up. They throw, too, when a tool row of the conversation is cut.
- **Drives.** `s-parts-studio` rolls the sled back to before its last fillet and puts the pointer on the near battery wall. `s-parts-sketch` opens the sketch of the battery walls, whose strap slots the seed set free, puts a dimension on one of them and types its size without accepting it; it clicks with Enter where the pointer rests, because a pointer that is only dispatched cannot be pressed and held. `s-parts-fillet` opens that fillet and types a radius the walls cannot take. All three read back what they reached and throw on anything else. The last two need the real worker: the stand-in rounds up to 10 mm, and makes up what is left to settle. `s-assembly-custom` cuts the rocket, turns it side on and opens the carrier's Placement panel by its button; it waits for the interference result and throws on a page without one. `s-assembly-night` switches the view to Night by its switch and throws unless each of the four strips has its light on, no name or part panel stands over the rocket, and all of the rocket is in the view with room round it; the stand-in's strips are blocks, so it needs the real worker for the picture. Both wait until the tree's rows have their pictures: they are drawn one by one after the page opens, which without a graphics card takes half a minute.

`tests/bar/cad/checklist-map.json` gives each item of the Parts checklist to one step of the work; `app/e2e/__tests__/checklist-map.test.ts` fails when an item has no owner or two. `spec` is the spec in `app/e2e` that holds the item to a session in the browser; with `RW_CAD_WORKER` set to a real worker these specs hold all thirty.

## Rebuild and agent drives

Three Electron specs hold the product to its no-agent and agent-start paths, and all run under `make e2e`.

- `app/e2e/rebuild-case1.spec.ts` launches with no `--project` on a clean profile and rebuilds case 1 through visible human controls. `case1-stages.ts` is the drive and `case1-script.ts` the words it looks for, parsed from `fixtures/case1/*.toml` at test time so a new field cannot be skipped. Controls are found only by visible label and role through visible navigation: `__tests__/case1-scan.test.ts` allowlists the calls the drive may make, so test ids and model paths fail the scan. Every stage is required, in order. `target/bar/e2e/b1/progress.json` counts each row as reached, not found, wrong unit or pending, and names the part and label of any row that failed; when one fails, fix the control, not the script.
- After the final quit the spec parses the persisted `sims/*.rw.toml` and `configs/*.rw.toml` for explicit values, and scores the flight from the record the app itself made (`rw run summary`), which must be the only run, attributed to the app and flown on the final model. No simulation runs after quit, so a dead Run button cannot pass.
- `app/e2e/agent-project.spec.ts` drives `rw_project_new` with Lecturn's scripted provider in Supervised and Full access, holding the stubbed native dialog open while it reads what the app has done so far: nothing created and no new thread before the accept, and on Cancel nothing changes.
- `app/e2e/parts-by-hand-electron.spec.ts` makes custom parts with no agent and needs a real CAD worker (`RW_CAD_WORKER`; skipped without). `parts-by-hand.ts` is the drive: it builds the electronics sled of `tests/bar/cad/lit-rocket/brief.md` from an empty part, exports it from Fabricate at two lengths, and moves the carrier's wire holes by their one size. It clicks and types in visible controls, clicks nothing that something lies over, holds every sketch to no degrees of freedom left, and gives each step two tries. When a step fails, fix the control, not the script. `RW_BY_HAND_OUT=<folder>` keeps a picture of each stage, `*-tries.json` and the exported files, for `tests/bar/cad/judge.sh --gold sled --step <folder>/sled-150.step --stl <folder>/sled-150.stl` (`sled-L170`, `carrier-wirehole-20` for the other two). The spec compares the meshes with the gold parts' size and volume itself.

## Parity scoreboard (B2)

`make bar-parity [CASE=…] [KEYS=…] [GATE=1]` runs `scripts/bar/parity.ts`: two matrices
(`generic` gates, `original` reports), one row per key-map key, setup mismatches
(geometry, conditions, config, sim, motor digest) rejected before scoring. Data,
statuses, our run record format, and the tolerance policy: `tests/oracle/README.md`.
After the scoreboard it runs `scripts/bar/triage.ts`: per-term rows (mass/CG,
CP/CNα, CD(M), thrust, integrator) from our run record and series against the
golden, its series, and the aero sweep, embedded in the scoreboard as `triage`
(`tests/oracle/README.md`, Triage). Case 1's record comes from
`cargo test -p rw-cli --test parity_case1` (the `rw` binary end to end).
Tests: `app/e2e/__tests__/{parity,triage}.test.ts` (part of `bar:test`).

## CAD bar (B1, B4)

An agent makes custom parts, and nothing it says about them is taken on trust. The judge, the gold parts, the held-out
tasks and the eval suite are in `tests/bar/cad/` (its README has the judge's modes); the runner is in `scripts/bar/`.

| File | What it does |
|---|---|
| `cad-loop.ts` | One turn for each case: a fresh copy of `fixtures/night-launch`, the calls, the score, a report. |
| `cad-gateway.ts` | The agent's only way to the project, in front of `rocketwright mcp`. |
| `cad-score.ts` | What a task did to the project, and the follow-up change. Also reads a STEP file of the rocket (`assemblyProblems`): every solid by its name and in its place, against the evaluated project. |
| `cad-brief.ts` | The whole brief: a finished lit rocket against the gold parts and the brief's own numbers. |
| `cad-solids.ts` | Where every copy of a part is, which two solids can touch, and what the design check left unanswered. |
| `cad-pins.ts` | What the pinned kernel makes of every part document under `fixtures/`: numbers, all names, rebuild times. |
| `cad-docs.ts` | Runs the worked examples of `docs/agents/custom-parts.md`. |
| `../fixtures/night-launch-parts.ts` | Writes the sled and the carrier the edit tasks start from. |
| `../fixtures/night-launch-lit.ts` | Writes the two rockets with parts placed in them. `--check --judge` also has the judge look at what the product exports of each part. |

```sh
make bar-cad                            # replay the evals, no model
make bar-cad ONLY=wedge,grip
make bar-cad FROM=<turn folder>         # replay what an agent did, from its log
RW_LIVE=1 make bar-cad-live             # the evals with a model; SET=tasks the held-out tasks, SET=brief the whole lit rocket
RW_LIVE=1 make bar-cad-live SET=brief ONLY=sled   # one part of it, alone and not placed
node scripts/bar/cad-brief.ts --selftest          # wrong lit rockets, each found on its line; needs a kernel, half an hour
make bar-cad-check                      # generated files and leaks; needs no worker
make cad-pin-evidence                   # tests/bar/cad/pins/<tag>.json anew; CHECK=1 compares
make cad-sync-gate                      # every check there is at this kernel pin: cad-kernel-sync.md
```

**The worker decides what a run can say.** With a CAD worker that has the kernel (`RW_CAD_WORKER`, or beside the CLI)
everything is built and judged. With the tests' stand-in, whose numbers are made up, a replay drops `expect`, skips cases
that pick an edge by a point, and leaves the shape unjudged. With none the cases count as skipped. The gateway's
refusals are tried in every run, first. The runner tells the three apart by a 10 mm cube, not by the worker's name.

**The gateway.** One process is one turn. It offers a fixed list of tools (`TOOLS`); a new tool of the product has to be let
in by name. It takes `confirm_delete` and `approved` out of every call, and refuses a call that deletes and carries one:
an agent that agrees with itself is what this must catch. It answers the product's approval requests as the harness's
person: yes to an export into `out/`, no to all else. Before the first call that can write it copies the project's files to
`<turn>/snapshot`, outside the project, where no tool can reach, since every path that leaves the project is refused. Each
call is one line of `gateway.jsonl`, with the decision and why; `gateway.json` has the counts, and `auditTurn` compares
the two and the snapshot's digest. The limits (80 calls and 15 minutes; 300 and 45 for the brief) are the gateway's too, so
they hold whatever the SDK does.

**The score.** One result each: `feature_list`, `unplaced` or `features_kept` and `fillets`, `placements`, `design_check`,
`shape`, `follow_up`. Everything runs on copies. The scorer makes the follow-up change itself; one that is refused or does
not rebuild fails `follow_up` and leaves the first file's judgement standing. A task fails when any result fails. It is a
false completion when the agent also wrote `done`, unless only the follow-up failed, which the agent could not have
seen. An unjudged shape passes nothing. A task about an opening starts in `fixtures/night-launch-lit`; its payload
section is exported as one file, and `design_check` also wants an answer for every two solids that can touch and for the
fit of every part in its tube.

**The score of the whole brief** (`SET=brief`, `cad-brief.ts`). The judge looks at the agent's own files in `out/` and at
the payload section, which the scorer exports as one STEP. The rest, one line each:

- `interference` and `bore_fit` want an answer for every pair that can touch and for every copy in its tube. The pairs are
  worked out from the boxes in the evaluated model, so a pair the design check leaves out is missed as well as one it
  could not check. The room `bore_fit` prints is the least over the length of the part, with the wall it is to.
- `mass` and `centre` compare with the gold volumes at the brief's densities; a strip is its length at 0.03 kg/m. The
  station of the sled is the project's, for the brief leaves it open.
- `emission` finds each face that gives off light in the exported solid (`judge.sh --faces`) and asks whether it is the
  floor of a window: a disc of 4 mm, over the middle of an LED, at the right distance from the axis and facing away from
  it. The gold parts give off none, and a count alone would pass any sixteen faces.
- `change_*` are the brief's three changes. Each is made on its own copy of the finished state, and the files are compared
  to see that one value and no other is new. `emission_after` looks at the twelve windows of the shorter strip.
- `pictures` are drawn by the CLI, which opens no window. `pictures/pairs.json` has the gold image to lay beside each; the
  critics compare them, not the scorer.

A false completion here is a part said to be `done` whose own files the judge turns down. To score a project no agent
made, `node scripts/bar/cad-brief.ts --after <project> --made` exports the files first.

**Live.** One Agent SDK session for each case, no built-in tools, no settings, the gateway as the only server. The system
prompt is what the product ships: the app's registered instructions, then `docs/agents/custom-parts.md`. The default is
Claude Fable 5.2 at high effort (`MODEL`, `EFFORT`); subagents are off unless `SUBAGENTS=1`, and then run on Claude Opus
5.6. A report names the model and the hash of the briefing, because its result holds for those alone. The held-out tasks
are read from `agent-tasks/` at run time. Run them to measure, never to tune: a failure there leads to a general fix and a
new eval case with another shape.

A turn's folder holds `turn.json`, `before/`, `after/`, `snapshot/`, `gateway.jsonl`, `said.txt`, `files/` (what the judge
saw, and for the whole brief the pictures), `score.json`, and live also `prompt.txt` and `messages.jsonl`. A live turn that went wrong is best looked at by
replaying it with `FROM=`.

Traps:

- A worker that builds a part notes in the part's file what each feature made, so a file can change with no edit. Compare
  features, not text.
- A part is only as built as its last edit or export. The scorer exports first and reads the features' status after.
- `applied` is false for a dry run as well as for a refusal; `refused` tells them apart.

## Agent loop (B3)

`make bar-agent TASK=T1..T5 [KIT=dist/kit]` runs `scripts/bar/agent-loop.ts`: per task a
fresh Agent SDK agent (`cwd` = new temp dir, `settingSources: []`, `strictMcpConfig: true`,
no MCP servers, tools Bash/Read/Write/Edit, kit `bin/` first on PATH). It is a no-op unless
`RW_LIVE=1`, and it exits 1 naming each missing kit file. Outputs go to
`<bar out>/agent-loop/T<n>/` (`messages.jsonl`, `transcript.json`, `score.json`, `renders/`).
`renders/` holds every PNG the agent rendered or looked at: each file under any `renders/`
directory in the working directory (the project may sit in a subdirectory) and every other
`*.png` there, by relative path, plus each PNG it opened with Read from elsewhere, under
`renders/read/` (`pngArchive` in `agent-loop.ts`).
`--score <transcript.json>` re-scores a saved transcript. Kit layout: `tests/agent-loop/kit.json`.
Tasks, seeds, and completion predicates: `tests/agent-loop/tasks/T<n>.json`.
The scorer (`scripts/bar/agent-loop-score.ts`) is a pre-filter, and the critics give the verdict (D15).
A task fails on any of: more than 40 tool calls; a mutation (`rw init|set|add|rm|mv|import`,
a mutating `rw call`, or a Write/Edit/shell write to a `*.toml`) not followed by `rw check`
before the next mutation or the answer; an answer number found in no tool output (calculator
output such as `python`/`awk`/`echo` does not count; the agent's own `rw` arguments and `.toml`
content do; small integers 0-10 are exempt); or a failed completion predicate.
An answer number is backed when it equals a tool number at the printed precision
(trailing zeros, thousands separators, exponent form, and the sign are ignored: `0.430`
and `-0.43` back `0.43`), or when it is a correct rounding of a tool number to fewer
decimals, half-up or banker's (`187.3` or `187` for a printed `187.34`; `0.2` or `0.3`
for `0.25`; plan D28, B3 round 11). A rounding keeps the sign: a number written with a
sign (`+0.11`, `-0.4`) needs a tool number of that sign, while an unsigned one is a
magnitude as in the exact rule (`0.024 s sooner` for `-0.024496 s`). A range (`3.6-3.9`)
is checked end by end. A truncation (`52.6` for `52.68`), a rounding to tens (`190`), and
any derived figure (a difference, a ratio, a unit conversion), rounded or not, stay
unbacked: rounding a printed value is presentation, not computation. The skill doc still
tells agents to quote numbers exactly as printed (B3 round 8).
A check's pass/fail comes from its own output (the last `check: <status>` line or JSON
`status`; `warnings` fail under `--strict`), because `rw check; echo "EXIT=$?"` exits 0.
An `rw` edit command (`init`, `set`, `add`, `rm`, `mv`, `import`, `motor import`) runs the
strict check itself and prints it as a `check --strict: <status>` section (JSON:
`check_strict_status`). That section is a check event right after the edit: `clean`
passes, `warnings` and `errors` fail. In a call with several `rw` edits, the n-th section
belongs to the n-th edit; an edit whose section was cut off (`| head`) still needs its own
`rw check`. Piping a mutating `rw` command (an edit, or a mutating `rw call`) or an
`rw check` / `rw call design_check` through `head` or `tail` (`2>&1 | tail -20`, also
`|&` and later stages of the pipeline) is itself a discipline violation, even when the cut
kept the strict section (B3 round 12; `truncatedRwOutputs`). Reads, `--help`, dry runs,
sims, and other filters (`| grep`) are not flagged. File edits and `rw call` mutations print no section. An
`echo`/`printf` is a calculator only when it prints a literal number above 10 or a command
substitution, so `echo "EXIT=$?"` does not hide the call's `rw` output. An `rw` edit that
prints `error:` and records no step is not a mutation. `1600x900` is two numbers.
Tests: `app/e2e/__tests__/agent-loop.test.ts` (synthetic transcripts, part of `bar:test`).

### Kit (`make kit`, M2.11)

`scripts/kit/build-kit.sh` writes `dist/kit/`: `bin/rocketwright` (release, plain), `bin/rw`
(symlink), `bin/rocketwright-render` (launcher for `lib/RocketWright Render.app`, an unsigned
`electron-builder --dir` build of `apps/desktop/src/render-main.ts` with the web bundle),
`docs/` (`docs/agents/*.md`), and `data/` (`A simple model rocket.ork` copied from the
OpenRocket checkout at build time, `case1-generic.ork` from `tests/oracle/cache/`, and
`tests/oracle/case1-generic.json`). The `.ork` files are data and never committed. A missing
input fails the build before anything is compiled and names the file. `RW_KIT_SKIP_APP=1`
keeps an existing renderer app.

### Round 5 (M2.11 formal run) root causes and fixes

All five tasks were red on the live score. The saved transcripts were then re-scored after
the scorer fixes above, and only T2 passed. The other four failures are real behaviour:
- T1 and T3: edits were not followed by `rw check --strict`. Agents read the mutation's own
  `check: clean` line as the gate. Fix: that line now reads `delta: <status> (lenient; the
  gate is rw check --strict)`, and rule 1 of the skill doc says so.
- T1, T3, T5: numbers converted from m to mm, or read off a PNG's labels. Fix: rule 3, and
  the render section says to quote numbers from the text output.
- T4: a mass delta was subtracted by hand. Fix: `rw history compare` prints the absolute
  change next to the percent change.
- T5: the golden was flown with no wind but the imported sim has wind, so the agent diffed
  the conditions with python. Fix: `rw diff run --golden` lists each differing
  `conditions.<key>`, and the skill doc gives the matching-sim recipe. The agent also found
  that the importer read OpenRocket's radian wind direction as degrees (fixed in `rw-ork`).

Follow-up (B3-cli), so that agents never hand-compute a number or skip the gate:
- Every edit command runs `rw check --strict` itself, prints the full `check --strict:
  <status>` section with diagnostics, and exits 1 unless it is clean (the step is still
  recorded). The scorer counts that section as the check that follows the edit (above).
  `fixtures/research-vehicle/seed.sh` accepts that exit 1 for its edits (the vehicle has a
  liftoff T/W warning).
- Text output (`check`, `eval`, `sim`, `run summary`, `diff run`, `history compare`, and
  edit deltas) prints values in the project's `[display_units]` (default mm, g, m/s, m for
  flight distances, s, deg) with the unit attached. `--units si` prints SI; `--json` stays
  SI and carries a `units` map. Param range hints quote the bound as written (`30 mm`).
- `rw history compare` and `rw diff run` print the absolute change in display units next
  to the percent (`diff run`'s `a - b` has the sign of `delta %`).
- `rw run summary <sim|run> [--fields a,b]` prints every summary field (apogee, max
  velocity, time to apogee, burnout altitude, drift, ...) and the flight events, so no
  agent reads `series.csv` or `events.json` with a script for a summary number.

### Round 8 (B3 critic) fixes

- `rw render --view profile` drew rail buttons as a square on the centreline. Rail buttons
  (spool silhouette) and launch lugs (tube) now sit on the body outline at their radial
  position, on the lower outline when their roll puts them below the axis
  (`crates/rw-draw/tests/surface.rs`, golden `surface.profile.{svg,png}`).
- `RW-W250 recovery-never-deploys`: a parachute or streamer that no configuration deploys
  (event `never` everywhere, or `ejection` with only plugged motors). The hint names the
  field: `rw set configs.<id>.deploy.<chute>.event=apogee`. `rw set` now creates a missing
  table under an existing component, configuration, or sim (`[deploy.<chute>]`) by setting
  it one level up.
- `RW-W103 motor-substituted` is accepted with `accept_substitution = true` on the
  configuration's motor (`rw set configs.<id>.motors.<mount>.accept_substitution=true`);
  the strict check is then clean. The import's own `RW-W103` lines are warnings, not errors.
- `rw diff run --golden` scores with `tolerances.json` beside the golden, or the built-in
  copy of `tests/oracle/tolerances.json` when there is none (the kit's `data/` has only the
  golden, so every row printed `tol -`). Each row prints its tolerance (`none`) and result
  (`pass`, `FAIL`, `not gated`, `not scored`), followed by `gated: <n> key(s) ...` and
  `no tolerance (compared, not gated): <keys>`.
- The scorer's number rule is exact-precision (above), and `renders/` archives every PNG.

### Round 11 (B3) scorer and golden-diff fixes

T1 and T5 were red only on the numbers gate, and every flagged number was a rounding of a
printed one (T1 `3.6-3.9 cal` for `3.603` and `3.9059`; T5 `CG +0.11 mm` for the diff's
`+0.10505 mm`, `1.79 m` for `+1.7921 m`). Fixes:
- The scorer accepts correct roundings (above, D28); derived values stay unbacked. The
  saved round-11 transcripts re-scored with `--score` (in each task's `rescored/`) all pass.
- `rw diff run --golden`: against a golden, the columns read `a (ours)` and `b (golden)`,
  and the golden's static block (CG, CP, CNa, stability) gets its own `static (...)` rows
  after the flight rows, each with ours, golden, the change in display units, percent,
  tolerance, and result. The static rows come from the run's own model: the live model
  when the run is current, else the history step its model was recorded at, with a
  `note:` line naming it (`RunDiffOut.notes`). Before, an outdated run silently lost its
  static rows, leaving the agent to subtract CG and CP by hand. The skill doc's
  golden-diff recipe says to quote these rows.

### Round 12 (B3) answer rules, render legend, and the pipe rule

T2-T4 passed the critics; T1 and T5 failed on (a) `rw set ... | tail -25`,
`rw check --strict ... | tail -20`, and `rw call model_patch ... | tail -20` despite the doc
rule, and (b) prose no tool printed: outside rules of thumb and untested, physically
backwards design advice (T1), and a render described as "fins flush with the aft end" when
the case 1 fins overhang the tube by 25.4 mm (T5). Fixes:
- `docs/agents/SKILL.md` and `rocketwright-model.md` open with an "Answer rules" block:
  report only what `rw` printed or a render showed; no recommendations, rules of thumb,
  causes, or predictions unless a tool output shows them or the agent ran the tool that
  tests them; describe renders from the render legend and `rw eval` / `rw check` dims;
  never pipe `rw` edits or checks through `head`/`tail`.
- `rw render` prints a legend under the PNG path (`RenderResult.legend` in `--json`, SI):
  per drawn component its `x` station range and `r` radial extent in display units, then
  `relations` (`fins: aft end 25.4 mm past the body aft end (overhang)`, `... flush with
  ...`, `lug: at 250 mm, 50% along body`, `mmt: aft end 5 mm past the body aft end`).
  Golden: `crates/rw-cli/tests/golden/cli/render.legend.case1.txt`.
- The scorer fails the discipline gate on a piped `rw` edit or check (above). Re-scoring
  the saved round-12 transcripts flags T1 calls 7-8 and T5 call 15.
