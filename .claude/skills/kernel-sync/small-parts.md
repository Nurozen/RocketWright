# Step 7: a part made with the old kernel, opened with the new

The fixtures are five parts. For each thing the notes call wrong before, of a kind we
have, make the smallest part that shows it. Take the size from the notes, and work out
by hand what the volume should be. Vary the number that matters (2, 3, 4, 5 mm): on the
last move a chamfer was right at some sizes, still wrong at one and refused at the next
[v0.79.0].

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

Then, for each part:

| The new number is | |
| --- | --- |
| the size asked for, the old was not | better: a row in the upgrade report |
| still not the size asked for | the same, and a draft in `docs/dev/cad-upstream-gaps.md`, with what a user meets and how to repeat it |
| wrong, and the old was right | stop |
| refused, and was built | with the old result wrong: a row in the report, with the size that builds. With the old one right: stop |

A clean gate says nothing of a result that is new and still wrong [v0.79.0].

[v0.79.0]: ../../../docs/dev/cad-kernel-bump-v0.79.0.md
