# Step 7: a part made with the old kernel, opened with the new

The fixtures are five parts. For each thing the notes call wrong before, of a kind we
have, make the smallest part that shows it. Take the size from the notes, and work out
by hand what the volume should be. Vary the number that matters (2, 3, 4, 5 mm): on the
last move a chamfer was right at some sizes, still wrong at one and refused at the next
[v0.79.0]. Upstream's own issue often says how it means the size: a chamfer past a short
round was off by 0.03 % from our number, and right by theirs [v0.79.0].

```sh
mkdir "$W/p" && cd "$W/p"
"$W/old/rocketwright" init a --template empty
cat >ops.json <<'JSON'
[{"op": "create_part", "name": "Plate"},
 {"op": "add_feature", "name": "Outline", "feature": {"kind": "sketch", "on": {"plane": "xy"}}},
 {"op": "sketch_tool", "feature": "Outline", "tool": {"do": "draw", "shape": "rectangle",
   "from": "origin", "to": [30, 18], "width": "30 mm", "height": "18 mm"}},
 {"op": "add_feature", "name": "Plate", "feature": {"kind": "extrude", "profiles": {"sketch": "Outline"}, "distance": "7 mm"}},
 {"op": "add_feature", "name": "Round", "feature": {"kind": "fillet", "edges": [{"edge": [0, 0, 3.5]}], "radius": "3 mm"}}]
JSON
"$W/old/rocketwright" -C a part edit plate @ops.json
"$W/old/rocketwright" -C a part measure plate
cp -R a b && rm -rf b/.rw
"$REPO/target/rw-plain/rocketwright" -C b part build
cd "$REPO"
```

- `part edit` ends with 1 in this project, as the rocket in it is empty. What counts is
  the line of each feature, `ok` or its error, and the volume.
- `rw part help <kind>` has the fields of each kind and an example, and
  [docs/agents/custom-parts.md](../../../docs/agents/custom-parts.md) whole ones.
- Without `b/.rw` the new kernel has only what was saved, as in a user's clone.
- `part build` says what the new kernel makes of it: "makes the same of it", or "makes
  something else of it" with each number and the old one, or that it cannot be built.
  The saved numbers stay. With `--json` the word is in `parts[].upgrade.result`:
  `agrees`, `differs` or `cannot_build`.
- A case the old kernel refused has no saved part. Send the same ops with each of the
  two programs, each to a project of its own.
- `part names plate` of both shows whether names moved.
- An edge or face without a name of its own cannot be picked: two edges between the same
  two faces, say. Draw the part so that it has one.
- `a part was built and its result was not kept` is ours, not the kernel's. Send the
  features one call at a time.
- A refusal can be our own (`cad/crates/rw-cad/src/blend.rs`, `trust.rs`), with either
  kernel. It hides what the kernel makes, so look at the words.

## Parts at random

A few parts show what you thought of. For each kind that the notes or the diff touch,
make some hundred at random with both pairs, each in a project of its own, five at a
time: 460 blends took 6 minutes. Two things make them worth it:

- **Vary what is beside the feature**, not only its size: a blend with a pocket, a hole, a
  slot or another wall near its foot, one or two of them, upright and leaning.
- **Let the order of the features give the right volume.** The blend before the pocket is
  the same solid as the blend after it, and the easier one to build. Right is within 0.001
  mm³ and a ten-millionth of it.

Count right, refused and wrong for both pairs, and list each part that OLD built right and
NEW does not. One such part is a stop or a patch; 156 of 460 were one condition in one
function [v0.78.0]. After a patch the same parts must give the same numbers as OLD.

## What to make of it

Then, for each part:

| The new number is | |
| --- | --- |
| the size asked for, the old was not | better: a row in the upgrade report |
| still not the size asked for | the same, and a draft in `docs/dev/cad-upstream-gaps.md`, with what a user meets and how to repeat it |
| wrong, and the old was right | stop |
| refused, and was built | with the old result wrong: a row in the report, with the size that builds. With the old one right: stop |

A clean gate says nothing of a result that is new and still wrong [v0.79.0].

[v0.79.0]: ../../../docs/dev/cad-kernel-bump-v0.79.0.md
