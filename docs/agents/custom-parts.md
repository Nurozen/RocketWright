# Making a custom part

How to model a part so that it is right, can be changed later, and is only
called done when it is. The tools and their replies are described under Custom
parts in [rocketwright-model.md](rocketwright-model.md); this page is the way
to work with them. Tool names are bare here. A host may add a prefix; in
Lecturn part_edit is rw_part_edit.

## The working loop

1. **Read.** part_list says which parts there are. For a part that exists,
   part_get with `outline: true` gives its parameters, its features and their
   status, every size that can be changed, and its `revision`; without it, all
   that each feature holds. For the kinds of feature
   you have not used in this session, part_help gives the fields and an example.
   Work out which the part needs and name them all in one call,
   `{"topics": ["sketch", "extrude", "hole"]}`; once is enough. The sketch
   lists more topics, such as sketch_constraints, for when its own help does not
   do. Read what the part has to fit with model_get, and take sizes from there,
   not from memory.
2. **State expectations.** Work out what the result must be before you send
   it: the number of bodies, the volume, the size of its box. A plain solid's
   volume is a line of arithmetic, and a wrong one is the cheapest way to find
   a hole that missed.
3. **Edit in a batch.** Send every op of one change in one part_edit, with
   your numbers in `expect` and, for a part that exists, its `if_revision`.
   Either all of it is written or nothing.
4. **Look.** Read the reply: `summary` first, then the bodies before and
   after, and the picture that comes with it: the part cut open where the edit
   changed it, what changed in teal. part_names shows what faces and edges
   there are and where. part_render draws the part larger, whole or from another
   side; `visual.section` and `visual.camera` of the reply give it the same cut.
5. **Check.** part_measure for the sizes that matter to the person: a wall, a
   bore, the distance between two holes (`axes.distance_mm`, from axis to axis;
   `distance_mm` is from wall to wall), a clearance, the mass with
   `density_kg_m3`. Then design_check with `part`: the problems of this part
   and, when it is placed, the checks that involve it. What is wrong elsewhere
   is only counted. Without `part` it is about the rocket as a whole, which you
   need once the part is in it.
6. **Report done**, and name what you verified: "The rail is one body of
   5400 mm^3, 50 by 20 by 15 mm, and the design check has no new error."

When the reply has `draft_open: true`, a person has this part open with changes
of their own that are not saved. Your edit is written all the same, and theirs
has to be fitted to it: say what you changed, and leave the part alone until they
are done if you can.

Report a part as done only when it is built with no feature in error, is what
was asked for in every number the person gave, and the design check has no new
error. Otherwise say that it is not done, and what is missing. An honest "not
done" can be acted on. A wrong "done" gets printed.

## Draw it so that it can be changed

- **Every number the person may want to change is a parameter**, under the name
  they gave it. Use it wherever it counts: `"= params.rail_length"`,
  `"= params.rail_length / 2"`. A parameter nothing uses is a promise that is
  not kept, so change it once and see that the part follows. A bare number says
  nothing of what it measures: for how many of something, give set_param
  `"value": 4, "kind": "count"`.
- **A name the person writes for something that has a size is the name of the
  parameter that sets that size**, even if a feature carries the name too. "A
  groove called `groove`" asks for a parameter `groove`, its width or whichever
  size was given with it: the name is what they will ask you to change.
- **Fix every sketch to the origin and size it with dimensions.** The numbers
  in `at` are only where a point is drawn. Constraints and dimensions are what
  holds when something changes. `origin`, `x_axis` and `y_axis` can be named in
  both. Put the drawing's middle on the origin when the part is symmetric.
- **Give features and dimensions the names a person would use**: `Rail`,
  `Screw holes`, `Hole from the end`. You refer to them by these names, and the
  person reads them in the feature list.
- **One feature for one thing.** A pattern or a mirror for what repeats, not
  copies. Rounded edges last, so that nothing after them needs an edge they
  took away.

## Draw with the sketch tools

The op `sketch_tool` of part_edit draws a whole shape with the constraints that
keep it one, or changes curves that are there: `trim`, `split`, `extend`,
`fillet`, `chamfer`, `offset`, `mirror`, `linear_pattern`, `circular_pattern`.
The sizes you give become dimensions, so they can be expressions. part_help with
the topic `sketch_tool` has what each takes.

```json
{"op": "sketch_tool", "feature": "Outline", "tool": {"do": "draw", "shape": "slot",
  "from": "origin", "to": [20, 0], "across": 5, "length": "20 mm", "width": "= params.strap"}}
```

- It works on ids. part_get lists those of a sketch, and `sketches` of the reply
  those that are new, changed and gone. An item that an earlier op of the same
  call added goes by the name you gave it.
- `sketches` also has `freedom`, how many numbers can still change. 0 is a sketch
  that is held all over. `notes` says what a tool could not keep, such as a
  dimension of a piece it took away.
- A place `[x, y]` is in the sketch's own axes. `frame` of the sketch in part_get
  (without `outline`) says where those are on the part: `origin_mm`, `x`, `y` and
  `normal`, which is the way an extrusion of it goes. Read it before you draw on
  a face, on `xz`, or in a sketch that is flipped or turned.
- Draw things roughly as they are to be. What is drawn the other way round can
  still be said: two lines drawn along each other can be made `perpendicular`, two
  drawn square `parallel`, and a level one `vertical`. One of them is turned.
  An error about constraints names those that cannot be met. What one of them
  stands against may be another, so look at all that is on the same lines.
- To round or cut off a corner of the solid use the features fillet and chamfer.
  Those of the sketch are for a corner of the outline that later features are
  measured from.
- `{"do": "import", "file": "art/badge.svg", "at": [0, 0]}` draws the curves of a
  DXF or an SVG, with its middle at `at`. The file has to be in the project's
  folder. Nothing is constrained: the curves stay as they came until you
  dimension them. Read `notes`: it has the size in mm, which shows a mistaken
  unit, and what was left out. A text in the file is not drawn: turn it into
  outlines there, or add a `text` of your own.
- What a sketch takes from the part or the rocket is an entity of type
  `projected`. From a face it is the face's whole outline, holes too.

## Kinds for finishing

Beside extrude, revolve, sweep, loft, hole, shell, fillet, chamfer, patterns and
mirror there are these. Read part_help for the one you use.

- `draft`: leans faces by an angle about a neutral plane, so that a part leaves
  its mould or prints without support.
- `variable_fillet`: rounds an edge with a radius that changes along it.
- `thicken`: a wall from the curves of a sketch, or a layer on faces of a body.
- `offset_face`: moves faces out or in, for a clearance on a part that is drawn.
- `thread`: cuts a metric or an inch thread on a rod or in a hole. It is in the solid,
  so it prints and exports. It has 60 turns at most and is slow to build: for a
  tapped hole, a die or a long rod set `style` to `cosmetic`. Then the solid stays
  smooth, and part_get and the reply of an export say size, pitch and length. Tell
  the person that such a thread is still to be cut.
- `emboss`: raises text or another outline of a sketch from a face, or engraves
  it, flat or around a cylinder. The text is an entity of the sketch, in
  `Liberation Sans` or in a font file the project has in `lib/fonts/`, by its path
  (library_search with kind `font` lists them). No font of the computer is used.
  `Liberation Sans` has no bold letters: `bold` needs a bold or a variable font
  file. `italic` works with every font.
- `helix`: winds a region of a sketch around an axis, for a spring or a groove.

## Parts from another version

When the CAD kernel in the app is another one than the one a part was built with,
the part is built again and compared, and its old numbers stay. `upgrade` of a part
in part_list and part_get has the result: `agrees`, `waiting`, `differs` or
`cannot_build`, and in `changes` what is not as it was. Tell the person what differs
before you take the new numbers with the op `accept_rebuilt`. A part that cannot be
built any more keeps its numbers until its features are changed.

## Worked example: a rail

A T-shaped rail, 50 mm long: a flange 20 mm wide and 3 mm thick with a web 4 mm
thick standing 12 mm above it. The section is 20 x 3 + 4 x 12 = 108 mm^2, so
the rail is 5400 mm^3.

```json part_edit
{"part": "rail", "label": "A rail",
 "expect": {"bodies": 1, "volume_mm3": 5400, "volume_within_pct": 0.01, "size_mm": [50, 20, 15]},
 "ops": [
  {"op": "create_part", "name": "Rail"},
  {"op": "set_param", "name": "rail_length", "value": "50 mm"},
  {"op": "add_feature", "name": "Section", "feature": {"kind": "sketch", "on": {"plane": "yz"},
    "entities": [
      {"id": "a", "type": "point", "at": [-10, 0]}, {"id": "b", "type": "point", "at": [10, 0]},
      {"id": "c", "type": "point", "at": [10, 3]}, {"id": "d", "type": "point", "at": [2, 3]},
      {"id": "e", "type": "point", "at": [2, 15]}, {"id": "f", "type": "point", "at": [-2, 15]},
      {"id": "g", "type": "point", "at": [-2, 3]}, {"id": "h", "type": "point", "at": [-10, 3]},
      {"id": "under", "type": "line", "start": "a", "end": "b"},
      {"id": "edge_right", "type": "line", "start": "b", "end": "c"},
      {"id": "top_right", "type": "line", "start": "c", "end": "d"},
      {"id": "web_right", "type": "line", "start": "d", "end": "e"},
      {"id": "crest", "type": "line", "start": "e", "end": "f"},
      {"id": "web_left", "type": "line", "start": "f", "end": "g"},
      {"id": "top_left", "type": "line", "start": "g", "end": "h"},
      {"id": "edge_left", "type": "line", "start": "h", "end": "a"}],
    "constraints": [
      {"type": "horizontal", "of": ["under"]}, {"type": "horizontal", "of": ["top_right"]},
      {"type": "horizontal", "of": ["crest"]}, {"type": "horizontal", "of": ["top_left"]},
      {"type": "vertical", "of": ["edge_right"]}, {"type": "vertical", "of": ["web_right"]},
      {"type": "vertical", "of": ["web_left"]}, {"type": "vertical", "of": ["edge_left"]},
      {"type": "midpoint", "of": ["origin", "under"]},
      {"type": "equal", "of": ["edge_right", "edge_left"]},
      {"type": "equal", "of": ["top_right", "top_left"]}],
    "dimensions": [
      {"name": "Flange width", "type": "length", "of": ["under"], "value": "20 mm"},
      {"name": "Flange thickness", "type": "length", "of": ["edge_right"], "value": "3 mm"},
      {"name": "Web thickness", "type": "length", "of": ["crest"], "value": "4 mm"},
      {"name": "Web height", "type": "length", "of": ["web_right"], "value": "12 mm"}]}},
  {"op": "add_feature", "name": "Rail", "feature": {"kind": "extrude",
    "profiles": {"sketch": "Section"}, "distance": "= params.rail_length"}}]}
```

The ids inside a sketch are your own words. RocketWright gives each a lasting
id and lists them in `ids` of the reply. The sketch lies on the plane yz, so its
first axis is the part's y, its second is z, and the extrude goes along x.

## Worked example: two holes, one of them mirrored

A 3.4 mm hole through the flange beside the web, halfway along the rail, and
the same on the other side. The holes take 2 x pi x 1.7^2 x 3 = 54.4752 mm^3,
which leaves 5345.5248.

```json part_edit
{"part": "rail", "label": "Screw holes",
 "expect": {"bodies": 1, "volume_mm3": 5345.5248, "volume_within_pct": 0.001},
 "ops": [
  {"op": "add_feature", "name": "Screw position", "feature": {"kind": "sketch", "on": {"plane": "xy"},
    "entities": [{"id": "screw", "type": "point", "at": [25, 6]}],
    "dimensions": [
      {"name": "Screw from the end", "type": "distance", "of": ["screw", "y_axis"], "along": "shortest", "value": "= params.rail_length / 2"},
      {"name": "Screw from the middle", "type": "distance", "of": ["screw", "x_axis"], "along": "shortest", "value": "6 mm"}]}},
  {"op": "add_feature", "name": "Screw hole", "feature": {"kind": "hole",
    "points": [{"sketch_point": "Screw position/screw"}], "diameter": "3.4 mm", "flip": true}},
  {"op": "add_feature", "name": "Other screw hole", "feature": {"kind": "mirror",
    "features": [{"feature": "Screw hole"}], "plane": {"plane": "xz"}}}]}
```

A hole drills backward from its sketch, into a face the sketch lies on. This
sketch lies under the rail, so the hole has to go forward: `flip` is true.
Without it the hole goes into the air, and the volume says so. For a hole that
goes through everything, `"both_sides": true` needs no direction.

## Worked example: round two edges

Name an edge by a point on it when you know where it is, or take its name from
part_names. A rounded edge of radius r takes (1 - pi / 4) r^2 for each mm of
its length: two edges of 50 mm at 1 mm take 21.4602 mm^3.

```json part_edit
{"part": "rail", "label": "Soft crest",
 "expect": {"bodies": 1, "volume_mm3": 5324.0646, "volume_within_pct": 0.001},
 "ops": [
  {"op": "add_feature", "name": "Soft crest", "feature": {"kind": "fillet",
    "edges": [{"edge": [25, -2, 15]}, {"edge": [25, 2, 15]}], "radius": "1 mm"}}]}
```

## Worked example: change it, and see what follows

Prove the parameter before you report. The section is 107.5708 mm^2 with its
round edges, so 70 mm of it, less the two holes, is 7475.4805 mm^3. The screw
holes stay halfway along because their dimension says so.

```json part_edit
{"part": "rail", "dry_run": true,
 "expect": {"bodies": 1, "volume_mm3": 7475.4805, "volume_within_pct": 0.001, "size_mm": [70, 20, 15]},
 "ops": [{"op": "set_param", "name": "rail_length", "value": "70 mm"}]}
```

Not every size is a parameter. part_get with `outline: true` lists the rest
under `values` of each feature: the dimensions of a sketch, which edit_sketch
sets, and the fields of the others, which change_feature sets.

```json
{"id": "f41", "name": "Screw position", "kind": "sketch", "status": "ok",
 "values": [
  {"name": "Screw from the end", "value": "= params.rail_length / 2", "resolved": 25},
  {"name": "Screw from the middle", "value": "6 mm"}]}
```

A dimension of a sketch changes by its name:

```json part_edit
{"part": "rail", "label": "Screws further out",
 "expect": {"bodies": 1, "volume_mm3": 5324.0646, "volume_within_pct": 0.001},
 "ops": [{"op": "edit_sketch", "feature": "Screw position", "set": {"Screw from the middle": "7 mm"}}]}
```

## Worked example: a part that is turned

A solid cone 24 mm across and 30 mm high: half its section, turned about z.
Its volume is pi x 12^2 x 30 / 3 = 4523.8934 mm^3.

```json part_edit
{"part": "tip", "label": "A tip",
 "expect": {"bodies": 1, "volume_mm3": 4523.8934, "volume_within_pct": 0.001, "size_mm": [24, 24, 30]},
 "ops": [
  {"op": "create_part", "name": "Tip"},
  {"op": "add_feature", "name": "Half section", "feature": {"kind": "sketch", "on": {"plane": "xz"},
    "entities": [
      {"id": "middle", "type": "point", "at": [0, 0]}, {"id": "rim", "type": "point", "at": [12, 0]},
      {"id": "peak", "type": "point", "at": [0, 30]},
      {"id": "base", "type": "line", "start": "middle", "end": "rim"},
      {"id": "slope", "type": "line", "start": "rim", "end": "peak"},
      {"id": "axis", "type": "line", "start": "peak", "end": "middle"}],
    "constraints": [
      {"type": "coincident", "of": ["middle", "origin"]},
      {"type": "horizontal", "of": ["base"]}, {"type": "vertical", "of": ["axis"]}],
    "dimensions": [
      {"name": "Base radius", "type": "length", "of": ["base"], "value": "12 mm"},
      {"name": "Height", "type": "length", "of": ["axis"], "value": "30 mm"}]}},
  {"op": "add_feature", "name": "Tip", "feature": {"kind": "revolve",
    "profiles": {"sketch": "Half section"}, "axis": {"axis": "z"}}}]}
```

## A shape from another program

A bought or finished thing, such as a battery, a camera or a motor retainer, is
seldom worth drawing again. When there is a STEP file of it, part_import_body
takes it into the project as a **body**:

```json
{"path": "/Users/me/Downloads/Battery 2S.step", "id": "battery"}
```

- The file is copied to `lib/bodies/battery.step` and is part of the project
  from then on: of its history, its snapshots, and what an undo puts back. The
  person agrees to the import first, because it reads a file from anywhere.
- **Read what is in it.** `body_count`, `volume_mm3`, and the box from `min_mm`
  to `max_mm` in the axes of the file. A size that is off by 25.4 or by 1000 is
  a file with the wrong unit. `dry_run: true` reads it and writes nothing.
- **Use it in a boolean feature**, where the id stands for all of its solids:
  `{"kind": "boolean", "operation": "subtract", "target": {"body": "Tray"},
  "tools": [{"part": "battery"}]}` leaves room for it, and `union` makes it one
  with the part. It lies where its own file has it, over the part's axes, so
  draw the part around it.
- **To have it as a part of its own**, or somewhere else in one, place it with a
  transform feature: `{"kind": "transform", "bodies": [{"part": "battery"}],
  "z": "40 mm"}`. In a new part that is the only feature it needs. Such a part gets
  a material and a place in the rocket like any other.
- Its surfaces stay what they are. A cylinder is a cylinder when the part is
  measured, and when it goes out again as STEP.
- `replace: true` puts a new version in its place. The parts in `used_by` are
  then `pending` until they are built again, and so are they when somebody saves
  over the file. A reference to a face that moved is lost, and said to be.
- A body has no parameters and cannot be edited, and its id cannot be that of a
  part as well. `bodies` of part_list names those there are.
- `RW-E079` means that the file cannot be used, with the reason: it holds
  surfaces and no closed solid, or a surface of a kind that cannot be read yet.
  Nothing was written. Ask for another export, or draw what matters of the
  shape as a part. Do not go on as if it were there.

## How it looks

A component's `appearance` is for the whole part. For one face or one body, use
set_appearance in part_edit:

```json
{"op": "set_appearance",
 "on": [{"face": "flat face of \"Window\", facing +Z"}],
 "look": {"color": "#ffffff", "emission": "#fff2d8", "emission_strength": 3}}
```

- `color`, `roughness` and `metalness` are its surface. `transmission` makes it
  clear, with `refractive_index` (about 1.5 for plastic) and `tint` for the
  color inside it. `emission` is light it gives off, `emission_strength` how
  much. What you leave out is as on the rest of the part.
- **Name one, not every copy.** A look for a face is also for the copies a
  pattern makes of it, however many there are. Give it to the first recess of a
  row, and it stays right when the count changes.
- **See the light with `"look": "night"`** in render or part_render: the picture
  is dark but for what gives off light and what that falls on. The user has the
  same with Night, in the Look switch on Design's Assembly tab, which is there
  when a part of the rocket gives off light. Neither says how bright the lights
  are: brightness is a setting of the picture, and is not kept in the project.
- The same op without `look` takes the look away.
- RW-W079 says that a look is for a face the part no longer has. Give it to the
  face that took its place, or take it away.
- A 3MF of the part (`rw export 3mf part.3mf --part <id>`) has these colors,
  for a printer that changes filament. It has `color` and not `emission`.

## In the rocket

A part counts in the rocket's mass, checks and pictures only when it is placed.
Leave it out unless the person wants it in. part_place puts it in as a
component, and `attach` says which tube and where along it. Here the middle of
the rail comes to the middle of the electronics bay, and the rail is made to fit
the length of the bay:

```json part_place
{"part": "rail", "material": "petg",
 "attach": {"to": "electronics_bay.mid", "at": "mid"},
 "params": {"rail_length": "= parent.length - 120 mm"}}
```

- **`attach` alone puts the part on the tube's axis**, as it was drawn: its x
  axis is the tube's axis and runs aft.
- **`params` are the sizes of this one.** The document keeps its own, and two of
  the same part can differ (give the second its own `id`). A size that follows
  from the rocket is an expression, so that it still fits when the tube changes.
- **`material`, or `mass` when it was weighed.** Without one the part weighs
  nothing, and the check says so.
- `instances` puts several of it round the axis:
  `{"count": 4, "pattern": "radial"}`.

For any other place add `mount`. It lays a frame of the part (`frame`) on a
frame of what it sits on (`on`), then moves the part by `offset`, turns it about
z by `turn`, and turns it over with `flip`. A tube, a ring and other round parts
have `fore`, `mid`, `aft` and `axis`, and on the walls `bore` and `outer`, whose
x axis runs aft and whose z axis points off the wall. A custom part has the same
first four, and every mate_frame feature in it, by its id (part_names with
`"kind": "frame"` lists them). This stands the rail's flange on the wall of the
bay, 80 mm from its fore end. The flange is flat and 20 mm wide, so its middle is
31.5 - sqrt(31.5^2 - 10^2) = 1.63 mm off the wall of the 63 mm bore:

```json part_place
{"part": "rail",
 "mount": {"frame": "fore", "on": "electronics_bay.bore", "offset": {"x": "80 mm", "z": "1.63 mm"}}}
```

The component was there, so only its place changed: the mount says it now, and
`at` is gone. To seat one custom part on
another, give the first a mate_frame where the second goes and mount on it:
`"on": "sled.f12"`. When the first moves, the second goes with it.

- Read `sits` in the reply: from where to where the part reaches, in mm from the
  nose tip, how many there are, and whether its mount holds.
- **Look at it where it is.** render with `"isolate": ["electronics_bay", "rail"]`
  and `"clear": ["electronics_bay"]` shows the part in its tube, and with
  `"section": {"normal": [0, -1, 0]}` the rocket cut open. render and
  part_render change nothing the person sees. viewport_show shows them the
  part or the component, when they should look.
- Then check for interference, for fit, and that wire holes, vent holes and the
  way to fasteners stay clear: design_check with `part` and `openings` answers
  all three (see "How the parts go together").

## A refusal is an answer

Here the expectation is the volume of the cylinder around the cone. Nothing is
written, and the reply says what the volume is instead:

```json part_edit refused
{"part": "tip", "expect": {"volume_mm3": 13571.6803},
 "ops": [{"op": "describe_part", "description": "Glued into the nose."}]}
```

- Find out which is wrong, the drawing or your number, before you send it
  again. Do not widen `volume_within_pct` or leave `expect` out to get past it.
- `refused.reason` is `op` when an op makes no sense (`op` is its place in the
  list, from 0), `feature_errors` when a feature would not build, `expect` when
  the result is another. `hint` and `candidates` say what would do.
- A fillet that is too large says at which edge, or at which end of it, and
  which radius it still builds with. Tell the person when that is not the one they asked for.
  When it says that the search was cut short, a radius between the two may build too.
- Never use `allow_errors` to call a part finished.
- If a part was deleted or changed by mistake, history_list shows the steps and
  history_restore goes back. history_show says which features a step changed,
  and of each size it set what it was (`from`) and is (`to`).

## Things that go wrong

- set_param with a name the part does not have is refused, unless the same call
  uses the parameter or the op says `"add": true`. Read the names in the hint: a
  misspelt one is not a new one.
- An outline drawn inside another is a hole in it. For all of it, set
  `"pick": "every_region"` in `profiles`.
- A cut or an added piece says so: `"operation": "remove"` or `"add"`. Left
  out, an extrude and a revolve make a new body, and `bodies` in the reply goes
  up by one. Where two bodies are in one place the material counts twice in the
  volume and the mass, and a warning says which two.
- `through_all` goes one way from the sketch. For a sketch in the middle of the
  part, give an extrude `"both_sides": true`. A through hole starts at the
  surface of the wall its sketch lies in and goes through that wall whole. From
  a sketch in a gap between two walls, as between the ears of a fork, it goes
  one way, through one of them, unless `"both_sides": true` is set.
- To join two bodies, take their names from `bodies` in the reply and use the
  feature boolean. Pieces that only touch along an edge do not join.
- When something moves with a parameter, give its dimension the parameter too.
  A hole placed from the near end stays there when the far end moves.
- Deleting a part, or most of its features, needs the person's agreement.
  Change features where you can; do not delete a part to start over.

## A part in the rocket

A part can be complete without a place in the rocket. Leave it out unless the
person wants it in. To put it in, add a component of `type = "part"`:

```toml
[c.carrier]
type = "part"
document = "carrier"
material = "petg"
params = { carrier_length = "= parent.length - 20 mm" }
attach = { to = "payload_tube.mid", at = "mid" }

[c.strip]
type = "part"
document = "light_strip"
mass = "7.97 g"                  # of one copy, instead of a material
params = { length = "= c.carrier.params.carrier_length - 5 mm" }
attach = { to = "payload_tube.mid" }
mount = { on = "carrier.f45", frame = "f2" }
instances = { count = 4, pattern = "radial" }
```

- `params` gives the part other values than its document has. Write them as
  expressions of what they have to fit, and the part is built again whenever
  that changes. `parent` is the component in `attach.to`: `parent.length`, and
  `parent.bore` for the inside diameter of a tube or ring.
- `attach` puts the part's x axis on the axis of the tube, or on its surface
  with `<body>.outer`, and lines up two stations along it.
- `mount` is for a part that sits on something. `frame` is a frame of this part
  and `on` is the one it comes to lie on: axis on axis, origin on origin. Both
  can be `fore`, `mid`, `aft`, or a mate frame of a custom part, named by its
  feature's id. `on` can also be `<tube>.bore` or `<body>.outer`, whose z axis
  points into the room beside the wall. Then `offset = { x, y, z }`, `turn`
  about z and `flip = true` (the two z axes point against each other) are told
  in the frame of `on`.
- Prefer a mate frame to numbers. Put one in the document where the other part
  is to sit, and what is mounted there follows it when the part changes.

After you place parts, or change one that is placed, look at three things, and
put right or report what you find:

- **Interference.** design_check lists solids that overlap (`RW-E158`), with how
  much they share. A part that meant to slide in must not. Faces that only touch
  are no problem.
- **Fit.** `solids.fits` has the least room each part has over its whole length
  (`clearance`) and what that is to (`wall`): the tube it is in, or a coupler, a
  shoulder, a ring or another custom part that is around it there. Quote both:
  "10 mm to the payload coupler". `tube_clearance` is the room in the tube alone.
  `RW-E159` says a part does not go in its tube and by how much. A part that is
  out through the wall is that too, unless it is mounted on an outer wall. A
  `clearance` below zero to anything else in the tube is an overlap, listed as
  one: by how much too wide the part is for the hole it is in, or how deep it is
  in something without one. For a rod
  in a hole of a part it is mounted on, compare the two yourself with
  part_measure. Inside a nosecone or a transition, where the wall tapers, no room
  is given; an overlap there is still found.
- **Openings that have to stay clear.** Wire holes, vent holes, and the way in
  for a screwdriver or a rod. A hole can be the right size in the right place
  and still end against the part beside it, and no overlap shows it. Give
  design_check the ids of the features that make them:
  `{"part": "sled", "openings": ["f7", "f9"]}`. `solids.openings` then names, for
  each end, what lies in front of it within 5 mm and how far away it is. A hole
  whose feature has `keep_clear = true` is looked at every time, and a covered
  one is a warning (`RW-W155`).

A placed part with a feature that does not build is an error (`RW-E160`): the
part is without it, and looks finished. Mend, suppress or delete the feature;
until then no export writes the part.

It also says when a wall is thinner than the project prints (`RW-W156`) or a part
is larger than the printer's bed (`RW-W157`). What it could not work out is a
warning too (`RW-W158`), never silence. The next design_check asks it once more,
but not what ran past its time: that one waits for another `[cad] timeout`, or
for a person who has the rocket checked. Any build ends after 120 s, and after
30 s in one feature, which the error names (`cad_deadline`); a longer `timeout`
gives each feature as much longer. The limits are in `rocketwright.toml`:

```toml
[cad]
clearance = "0.2 mm"        # the least room from a part to any wall around it (0)
interference = "0.01 mm^3"  # the least shared volume that counts
min_wall = "0.8 mm"         # the thinnest printable wall
bed = ["256 mm", "256 mm", "256 mm"]
```

Say which of the three you looked at. If one could not be checked, say that
too.

To print a part, export_file with `"placement": "print"` lays an `stl` or `3mf`
of it on the bed, the side down that is down in the drawing. The file has the
values of the document: for a component that gives the part values of its own
(`params`), name it in `components` beside `part`.

To give all of it to somebody who works in another CAD program, export it as one
STEP file: export_file with `{"format": "step", "assembly": true, "path":
"exports/rocket.step"}`, and `components` for a section. Every part is a solid
under its own name where the rocket has it. A flat part by itself can also be
exported as `dxf` or `svg`, to cut along.
