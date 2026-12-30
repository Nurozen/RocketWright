# Controls: files the judge must fail

None is committed. `../judge.sh --selftest` has `make_controls.py` make them from the gold parts in a temporary folder, then
checks that each fails, and on the check named here. To look at them: `../judge.sh --controls <folder>`.
The two `-moved` files must fail on that check and no other.

| File | Judged as | What is wrong | Caught by |
|---|---|---|---|
| `carrier-faceted.step` | carrier | Built from 180-sided polygons instead of circles. Volume, size and validity all pass. | round faces |
| `sled-scaled-1.01.stl` | sled | The gold sled mesh scaled by 1.01. | size, volume |
| `carrier-missing-wire-hole.step` | carrier | Only three of the four wire holes. | volume, placement, round faces |
| `carrier-missing-wire-hole.stl` | carrier | The same part as a mesh. The missing hole is 0.06 % of the volume, inside the 0.5 % mesh limit. | holes |
| `led-missing-triangle.stl` | led | The gold LED mesh with one triangle removed. | manifold, slicer, openscad |
| `led-as-splines.step` | led | The gold LED with every face turned into a B-spline surface. | round faces, b-splines |
| `sled-switch-hole-moved.step` | sled | The gold sled with its 6.2 mm switch hole moved from X = 6 to X = 10. Volume, size and number of round faces are unchanged; the centre of mass moves 0.0074 mm, inside its 0.02 mm limit. | round axes |
| `carrier-wire-hole-moved.step` | carrier | One of the four 6 mm wire holes at X = 20 instead of 15. | round axes |

`round axes` compares every distinct cylinder of a STEP (diameter and axis) with gold's. It cannot tell on
which side of the part a hole sits when another hole of the same diameter shares its axis: the carrier's
wire holes are two such pairs, so a missing one is caught by the count (`round faces`), not here.

The self-test also makes bad files for the agent tasks: T02 with its vent holes on a 44 mm circle, T08 with pitch 18 and T09 with its bolt circle at 40 mm (`../agent-tasks/build_shapes.py`), which
must fail `judge_task.py` on `round axes`. T08 and T09 fail on nothing else; T02's holes then just touch the 38 mm bore,
so it also fails `valid solid`. T02 with its holes bunched fails on `balance` alone. Each comes with a right
follow-up, so condition 4 passes. The unedited gold sled is handed in for E01, E02 and E03 and must fail too.
Three right parts fail condition 4 alone: no follow-up, one that is not a STEP file, and one with half its edit made.
