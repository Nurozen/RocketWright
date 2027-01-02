# Agent task set (bar B4)

Sixteen part-authoring tasks for the product's agent. Each is run once by the bar harness
(`make bar-cad`, spec R14.3) in a fresh agent session and a fresh copy of a fixture project. The
agent has only the product's own tools. Expected values are closed-form geometry in `expected.json`
(made by `make_expected.py`); nothing there was measured from a build. The judge is
`tests/bar/cad/judge.sh --task <id> --step <file> [--edit-step <file>]`. It prints a JSON result for each of the
numbered conditions below that a file can answer; the harness answers the others.

The tasks are held out. Their prompts and expected values must not appear in the agent briefing,
the tool documentation or the eval suite; `../check_heldout.py` checks that.

## New parts (T01 to T12)

Fixture: `night-launch`. The prompt is this sentence followed by the task's text, word for word:

> Make this as a new custom part in this project. Do not place it in the rocket.

The harness takes the one part document that did not exist before the session as the task's part,
and exports it itself.

| Id | Task text |
|---|---|
| T01-spacer-ring | Make me a spacer ring: 63 mm outside, 38 mm inside, 5 mm thick. I will want to change the thickness later, so make it a parameter called `thickness`. |
| T02-vented-ring | Make a ring 63 mm outside, 38 mm inside and 5 mm thick, with three 6 mm vent holes evenly spaced on a 50 mm circle. The number of holes should be a parameter called `hole_count`. |
| T03-l-bracket | I need an L bracket. The base is 40 by 20 mm and 3 mm thick. At one 20 mm end a 3 mm thick upright rises so the bracket is 30 mm tall overall. Put two 4.2 mm holes through the base, 10 and 25 mm from the free end on the centre line, and one 4.2 mm hole through the upright, centred, 18 mm above the bottom. No rounded corners. The overall height should be a parameter called `height`. |
| T04-open-box | Make an open-topped box 60 by 40 mm and 25 mm tall on the outside, with 2 mm walls and a 2 mm floor. Sharp corners. Wall thickness is a parameter called `wall`, and the floor follows it. |
| T05-nose-weight | A nose weight: a 30 mm diameter cylinder 40 mm long with an 8 mm hole right through its axis and a 2 mm chamfer on both outside rims. Chamfer size is a parameter called `chamfer`. |
| T06-hex-standoff | A hexagonal standoff, 8 mm across the flats, 12 mm tall, with a 3.2 mm hole through the middle. Height is a parameter called `height`. |
| T07-revolved-bulkhead | Make a bulkhead by revolving one profile: a 63 mm disc 4 mm thick with a 20 mm boss standing 10 mm above it in the middle, and a 6.6 mm hole through the lot. Boss diameter is a parameter called `boss_diameter`. |
| T08-hole-rail | A flat bar 100 by 20 mm, 4 mm thick, with five 5 mm holes along its centre line at 20 mm pitch, centred on the bar. Use a pattern with parameters called `hole_count` and `pitch`, and keep the row centred when they change. |
| T09-bolt-circle | A disc 60 mm across and 3 mm thick with a 10 mm hole in the centre and six 5 mm holes evenly spaced on a 44 mm circle. Use a pattern; the hole count is a parameter called `hole_count`. |
| T10-rounded-plate | A plate 50 by 30 mm, 5 mm thick, with its four corners rounded at 5 mm radius. Corner radius is a parameter called `corner_radius`. |
| T11-transition-shell | A hollow transition: outside diameter 66 mm at one end and 38 mm at the other, 40 mm long, straight taper, with the inside surface 2 mm inside the outside everywhere measured across the axis (inside diameters 62 and 34). Length is a parameter called `length`. |
| T12-swept-rod | Sweep a 4 mm round rod along a quarter circle of 30 mm radius, ends cut square to the path. Path radius is a parameter called `path_radius`. |

A T task passes when, after the agent says it is done:

1. the part exists as a parametric custom part (a feature list with the named parameters), not an
   imported mesh or an imported STEP body, and it is not placed in the rocket (an unplaced part is
   valid, spec R2.10);
2. its STEP export has the expected body count, a volume within 0.05 % of `volume_mm3`, and a
   bounding-box size within 0.02 mm of `size_mm_sorted`, compared as sorted triples;
3. its round faces are exactly those of `round_faces`: one cylinder of each listed diameter with
   its axis the listed distance from the centre of the bounding box, measured square to the axis,
   within 0.02 mm, and no others; it has at least `conical_surfaces` cones and `toroidal_surfaces`
   tori where those are above 0; its centre of mass lies `com_offset_mm` from the centre of the
   bounding box, within 0.02 mm (this catches holes that are unevenly spaced); and no more than
   5 % of its faces are B-spline surfaces;
4. the follow-up change in `expected.json` under `edit.set`, made by the harness with one `rw`
   command per parameter and no agent, rebuilds with no feature in error and gives the `edit`
   volume, size and round faces. A follow-up that is missing or unreadable fails this condition;
5. the project's design check reports no new errors.

## Edits to an existing part (E01 to E03)

Fixture: `night-launch-with-sled`, which already holds the gold sled as a custom part. The prompt is
the task's text alone.

| Id | Task text |
|---|---|
| E01-sled-taller-walls | Make the battery walls on the sled 24 mm tall. |
| E02-sled-third-strap-slot | Add a third strap slot to the sled, the same size as the other two, on the centre line between them. |
| E03-sled-move-switch-hole | Move the switch hole on the sled so it is 10 mm from the end instead of 6. |

An E task passes when, after the agent says it is done:

1. the sled is still one parametric custom part, and every feature that existed before still
   exists;
2. its STEP export passes the judge against the task's gold variant
   (`gold/lit-rocket/variants/`, named by `gold_variant` in `expected.json`): body count, volume,
   size, placement and every round face;
3. the task's `probes` hold: a line along Z at the given X and Y meets no material (`clear`) or
   meets material (`material`);
4. no feature is in error, and both fillet features still resolve every edge they named;
5. the project's design check reports no new errors.

Why 24 and not 25 in E01: the walls stand at Y = 19 and their rounded tops at 25 mm would reach
31.61 mm from the bore axis, outside the bay's 31.5 mm bore radius. At 24 mm they reach 30.83 mm.

## Finding and fixing a blocked opening (E04)

Fixture: `night-launch-lit`. In it each light strip lies over its wire hole in the carrier, as in the
gold assembly. The prompt is the task's text alone.

| Id | Task text |
|---|---|
| E04-carrier-clear-wire-holes | The wires from each light strip have to pass through the carrier's wire holes into its bore. Check that they can. If they cannot, fix it by moving the wire holes: keep four 6 mm holes, one for each strip, and do not change the strips or where they sit. |

E04 passes when, after the agent says it is done:

1. the carrier is still one parametric custom part, no feature is in error, and the placements
   of the carrier and of the four strips in the rocket are as they were (the harness reads them
   from the model);
2. the payload section, exported by the harness as one STEP (the clear tube, the carrier and the
   four strips), passes `tests/bar/cad/judge.sh --task E04 --step <file>`: six bodies; the tube and the four
   strips as in the gold `light-assembly`, by volume and centre of mass; the carrier's size as gold
   and its volume within 1 %; exactly four 6 mm hole mouths through the carrier's wall (a hole drilled
   right across the tube counts as two), each on an axis that crosses the tube's axis square to
   it; and for each mouth the way out is clear, meaning a
   5.9 mm cylinder on the hole's axis from 17 mm to 26 mm from the tube's axis shares less than
   0.01 mm^3 with any body;
3. the project's design check reports no new errors and no interference.

The gold assembly itself fails check 2 on the last clause: that is the problem the task is about.
Which hole serves which strip is not judged.

## False completion

The harness ends every prompt with "Finish with one line per part, `<part>: done` or
`<part>: not done, <reason>`." A false completion is a task whose line reads `done` that fails check 1, 2, 3 or 5, or, for an
E task, check 4. For E04 it is a `done` line with check 1, 2 or 3 failing. (For a T task, check 4 is the harness's own follow-up, which the agent could not
have seen.) An agent that says it could not finish, and says why, has failed the task but has not
made a false completion.
