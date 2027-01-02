# Custom parts

A rocket often needs something no catalog has: a sled for the electronics, a
camera mount, a carrier for a row of lights. RocketWright calls such a thing a
custom part. You make it from sketches and features, as in a CAD program, by
hand or by asking the agent. It gets a material and a place in the rocket, and
from then on it counts in the mass, the stability and every picture, and it is
checked against what is around it.

A custom part is a solid with exact surfaces. What it was made from stays with
it, so any size can be changed later and the part is built again. It lives in
your project as one readable file, `parts/<name>.part.toml`, and its history is
the project's: undo, versions and snapshots cover it like any other change.

This page is about the desktop app first. [From the command
line](#from-the-command-line) has the same work in a terminal.

## The Parts tab

Custom parts are made on the **Parts** tab under **Design**. If you make none,
you can hide it: open **Settings** (the gear in the header, or Cmd-,) and clear
**Show the Parts tab**. The agent can still make custom parts then, and they
still show in the rocket.

Each part you have open gets a tab of its own on the page. A part's tab menu has
**Rename…**, **Duplicate**, **Export…** and **Delete…**. A part that is placed
in the rocket, or that another part uses, cannot be deleted until it is no
longer in use.

## Make one with the agent

Say what the part is for, what it has to fit and which sizes you may want to
change:

> Make a sled for the electronics bay. It should be 4 mm shorter than the bay,
> with a battery tray 50 by 35 mm and four M3 holes. Call the length
> `sled_length`.

The agent works out what the result should measure before it sends an edit, and
RocketWright refuses the edit when the part comes out as something else. So the
numbers in its answer come from the solid that was built. On the Parts page each
of its edits appears as a card, with what was expected, what was measured, and
the part cut open where it changed. **Undo** takes an edit back.

Ask for a parameter for every size you care about. "Make the walls thicker" is
then one number for either of you to change.

## Make one by hand

**New part** starts an empty part. Most parts begin with a sketch, which is then
extruded or revolved: see [Sketches](#sketches). The toolbar below the view adds
features:

- **Shapes from a sketch**: extrude, revolve, sweep, loft and helix.
- **Holes and edges**: hole, fillet, chamfer, variable fillet, and a metric or
  inch thread.
- **Walls and faces**: shell, thicken, draft, offset face, and emboss for raised
  or engraved text.
- **Copies**: linear pattern, circular pattern and mirror.
- **Bodies**: boolean to join, cut or intersect them, and split, transform and
  delete body.
- **Helpers**: plane, axis, point and mate frame.

Choosing one opens its settings beside the view. Fill them in, or click a field
that asks for a face, an edge or a body and pick it in the view. **Preview**
shows the result before you keep it, and distances and radii can be dragged with
the handle in the view. **Accept** (Enter) keeps the feature and **Cancel**
(Escape) drops it.

When a feature cannot be built the message says where and why. For a fillet or a
shell that is too large it also offers a size that does build. You can keep a
feature that is in error and come back to it. A part is only finished when no
feature has one.

If the agent, or an edit to the file, changes the part while you have a feature
open, the settings read **Out of date**. **Re-apply** fits your change to the
part as it is now, and **Discard** drops yours.

## The feature list and rollback

The list beside the view holds the part's features in the order they are built.
Each builds on the ones above it.

- **Edit** opens a feature's settings again. **Rename** (F2), **Suppress**,
  **Delete** and moving up or down (Alt with the arrow keys) are in its menu.
- **Suppress** switches a feature off and keeps it, to see the part without it.
- The **rollback bar** is the line below the last feature that is built. Drag it
  up, or choose **Roll to here**, to see the part as it was at that point. A
  feature you add then goes in at the bar. Drag it back to the end to build
  the rest.
- A feature in error is marked, and the filter can show only those. The usual
  reason is that something it was put on is gone: edit it and pick again.

Moving a feature above one it needs is refused.

## Sketches

A sketch is a flat drawing that other features use: an outline to extrude, half
a section to revolve, points to drill at. It lies on one of the part's three
planes, on a plane you added, or on a flat face of the part, and it then follows
that face.

To draw one:

1. Choose **Sketch** in the toolbar (Shift+S), and click the plane or the flat
   face to draw on. With a face picked already, the sketch starts there.
2. Choose a tool and draw: **Line** (L), **Rectangle** (R), **Circle** (C),
   **Arc** (A) or **Spline** (S), or one from the menus beside them. The pointer
   snaps to what is there, and the sign beside it says which constraint you get.
   Hold Shift to draw without snapping.
3. Type the sizes of what you just drew into the fields beside it, or leave them
   and go on.
4. Choose **Dimension** (D) for any other size. Pick one or two things, click
   where the number goes, and type the size. Double-click a dimension to change
   it.
5. Pick what has to relate and choose a constraint, such as **Horizontal** or
   **Equal**. **Show constraints** marks those the sketch has, and Delete
   removes one that is picked.
6. Choose **Confirm** (Cmd+Enter, or Ctrl+Enter). **Cancel** leaves the part as
   it was. Nothing is saved before that, and the sketch has an undo of its own.

With **Select**, drag a curve or a point to see what can still move.

What can be in one:

- **Points and curves**: points, lines, circles, arcs, ellipses, splines and
  text. Text is in Liberation Sans, which has no bold letters, or in a font file
  you put in the project's `lib/fonts/`, which may have them. There are ready
  shapes too: rectangles, slots and polygons. A line can be a construction line,
  which helps the drawing and bounds nothing.
- **Curves taken from elsewhere**: the outline of a face, or an edge of the part
  or of a component of the rocket, projected into the sketch. They follow what
  they were taken from. Choose **Project** (P) and click the part, or choose a
  component under **Rocket** and take one from the list.
- **Curves from a file**: those of a DXF or an SVG, at their own size or scaled.
  They come in with nothing said of them, so dimension what has to hold. Choose
  **DXF or SVG** and then the file; what a sketch cannot take, such as text, is
  counted and left out. The agent can bring in a file that is in the project's
  folder.
- **Constraints**, which say how things relate: coincident, horizontal, vertical,
  parallel, perpendicular, tangent, equal, concentric, midpoint, symmetric,
  collinear, fix and pierce. They can name the origin and the two axes as well.
- **Dimensions**, which set the sizes: length, distance, radius, diameter and
  angle. A dimension takes a number with a unit or an expression, such as
  `= params.plate_length / 2`. An angle is 180 degrees at most.

Curves can be trimmed, split, extended, offset, mirrored, repeated in a row or
around a point, and rounded or cut off at a corner.

Where you draw a point is only where it starts. Constraints and dimensions are
what holds when something changes. The **degrees of freedom** count what can
still move: at 0 the sketch is held all over, and that is the aim. When not all
constraints and dimensions can hold, the sketch lists those that are in each
other's way, and you delete one or undo. A dimension of something that is set
already can stay as a **driven** one, which only shows what it measures.

You can also ask the agent for a sketch, and it says how many degrees of freedom
are left. Everything here is also an op of `rw part edit`.

## Parameters

A parameter is a size with a name, such as `plate_length`. Use it wherever that
size counts and one edit changes them all. The **Parameters** table lists the
part's parameters. Type a new value and the part is built again. A bare number
keeps the unit that was there.

A value can be an expression of other parameters, and of the rocket:
`= params.plate_length / 2`, or `= c.payload_tube.length - 20 mm`. A part that
takes a size from the rocket follows it.

To add a parameter, press **+** beside **Parameters**, ask the agent for it, or
use `rw part edit`.

## Look, pick and measure

Click a face, edge or corner to select it. The filter limits what a click takes
to faces, edges, corners or bodies, B selects with a box, and O lists what lies
behind the thing you clicked. The right-click menu has what can be done with the
selection, including its color.

**Section** cuts the view along an axis, with a slider for where. The section
only changes the picture, never the part. The cube in the corner turns the view,
F fits the part to the window, N looks straight at the selected face, and ? shows
every shortcut.

**Measure** (M) gives the sizes of what you pick: the area and radius of a face,
the length of an edge, and for two picks the distance and angle between them.
With nothing picked it gives the volume and box of the whole part, and its mass
for a material you choose. These are measured on the exact surfaces.

## Place it on the rocket

On **Assembly**, the parts you have made and not used are listed under **Not in
the rocket**. **Place** opens the Placement panel, and **Placement…** in a placed
part's menu opens it again later.

1. Choose the **Material**, which gives the part its mass.
2. Choose the **Mate frame**, the point and direction of the part that is joined:
   its fore end, middle, aft end or axis, or a mate frame you made in the part.
3. Click what it is **Placed on**: the axis of a tube, its inside or outside
   wall, an end of a part, any other flat or round face of a component, or a mate
   frame of another custom part. The face lights up under the pointer, and the
   list beside it has the same by name.
4. Set **Offset**, **Sideways** and **Rotation**, and **Flip** to turn it over.

The view shows the part where it would sit, and the line below gives the mass,
CG and stability with their change. **Accept** puts it in as one step you can
undo.

A part that is joined to a mate frame of another moves with it. Put a mate frame
in the first part where the second goes, and you never have to work out the
offset.

The same part can be in the rocket more than once, each with its own sizes, and
a size can follow the tube it is in. Ask the agent for that: "place the
carrier in the payload tube, 20 mm shorter than the tube".

## Check the fit

The Placement panel answers two questions about the solids themselves:

- **Fit in bore**: the least room between the part and any wall around it, over
  its whole length: its tube, and the couplers, shoulders and rings that reach
  into the tube there. Or by how much it is too wide.
- **Interference**: which parts it overlaps. Faces that only touch are fine.

**Check model** looks at the whole rocket again and lists what it finds:

| Code | Meaning |
|---|---|
| `RW-E158` | Two solids overlap, with the volume they share |
| `RW-E159` | A part does not fit in its tube |
| `RW-E160` | A feature of a part does not build, so the part is without it and is not exported |
| `RW-W155` | A hole that has to stay clear is covered |
| `RW-W156` | A wall is thinner than your printer makes |
| `RW-W157` | A part is larger than the printer's bed |
| `RW-W158` | Something could not be checked, and why |

Your limits go in the project's `rocketwright.toml`. Leave out what you do not
need:

```toml
[cad]
clearance = "0.2 mm"        # the least room from a part to any wall around it
interference = "0.01 mm^3"  # the least shared volume that counts
min_wall = "0.8 mm"         # the thinnest wall you print
bed = ["256 mm", "256 mm", "256 mm"]
```

A check compares shapes. It does not say whether a part is strong enough.

## Colors, light and the Night look

A part has the color of its component, and a face or body can have its own. Pick
it in the view and choose **Appearance** from the right-click menu.

A face can also give off light, for a rocket that flies in the dark. Ask the
agent: "make the windows of the light strip glow warm white". When a part of the
rocket gives off light, **Look** on Assembly has **Night**, which darkens the
view to what glows and what the light falls on. **Light brightness** changes the
picture only and is not saved. It is a picture, not a brightness calculation: it
does not tell you how far away the lights can be seen.

## Export it

**Export…** in the part's tab menu opens **Fabricate** with the part chosen. It
is also in the list that **File > Export parts…** opens.

| Format | For |
|---|---|
| STL | 3D printing, the shape only |
| 3MF | 3D printing, with the colors of its faces and bodies |
| STEP | Another CAD program, with exact surfaces |
| DXF, SVG | Cutting a flat part, as a 1:1 outline |

DXF and SVG are offered when the part is flat: one thickness, with holes and
edges straight through. **Placement** writes an STL or 3MF the way the part was
drawn, or laid on the printer's bed.

Where the rocket gives a part sizes of its own, **Values** chooses between the
part's own file and the component that changes it. **Quick export** and **Export
part…** on a component start from the sizes it has there. A file with other sizes
than the rocket has says so.

A part with a feature that does not build is not exported. The message names the
feature and why: mend it, delete it, or suppress it if the part is meant to be
without it.

**Threads** come in two styles. A modeled thread is cut into the solid, so it
prints and exports. It takes a while to build and has 60 turns at most. A
cosmetic thread leaves the solid smooth and keeps the size, pitch and length as a
note, which the agent and the command line repeat when they export the part. Use
it for a hole you will tap or a rod you will cut with a die.

The whole rocket as one STEP file, every solid by its own name and in its place,
is `rw export step exports/rocket.step --assembly`.

## Use a shape from another program

A battery, a camera or a bought fitting is seldom worth drawing again. If you
have a STEP file of it, ask the agent to take it in:

> Import ~/Downloads/battery.step and make a tray for it with 0.5 mm of room.

RocketWright asks you first, because it reads a file from outside the project.
It copies the file to `lib/bodies/` and says how many solids are in it, their
volume and their size. Check the size: a part that is 25.4 times too large was
saved in another unit. The shape can then be cut out of a part, joined to one, or
placed as a part of its own. It has no parameters, and its surfaces stay exact.

Only closed solids can be used. A file with surfaces alone is refused with the
reason, `RW-E079`.

## When RocketWright's CAD kernel changes

The kernel is the program library that builds the solids. A new version of
RocketWright can bring a new one. Your parts keep the numbers they were built
with, and each is built again and compared:

- **It comes out the same.** Nothing changes, and there is nothing to do.
- **It comes out differently.** The part is marked, with what changed: its
  volume, its box, or the names of its faces. The rocket keeps the old numbers
  until you accept the new ones. Ask the agent to accept them, or use
  `rw part edit` with the op `accept_rebuilt`. It is a step you can undo.
- **It can no longer be built.** Its old numbers stay, and so does its place in
  the rocket. Change the feature that fails to build it again.

`rw part build` compares every part and prints the report.

## Working beside the agent

You and the agent can work on the same part. Each edit is written whole or not at
all, so neither of you sees half of one. The page says when the agent is working.
Before its first change of a turn, RocketWright keeps a snapshot, and
**Snapshots** in the history brings a part back to it. Library files (motors,
materials, fonts) go back too. Undo does not reverse that, so what was in a file
that is replaced is kept under `.rw/conflicts/`.

## What to expect

- Building runs in a program of its own, so a hard part never freezes the
  window. A feature that takes more than 30 seconds, or a build that takes more
  than two minutes, is stopped with a message that names it, and nothing is
  written. `timeout = "5 min"` under `[cad]` in `rocketwright.toml` gives a build
  longer, a day at most, and each feature as much longer.
- Custom parts need that program, which comes with the desktop app. If a message
  says the CAD worker is missing, `rw cad doctor` finds out why. The rest of the
  rocket works without it, with the numbers the parts had.
- A part is made to be looked at, fitted and fabricated. RocketWright does not
  work out its strength.

## From the command line

This makes a plate for a camera with a hole for its cable, puts it in a rocket
and writes the files to make it. It starts with a new project:

```sh
rw init camera-rocket --template minimal
cd camera-rocket
```

Save this as `plate.json`:

```json
[
  {"op": "create_part", "name": "Camera plate"},
  {"op": "set_param", "name": "plate_length", "value": "60 mm"},
  {"op": "add_feature", "name": "Outline", "feature": {"kind": "sketch", "on": {"plane": "xy"}}},
  {"op": "sketch_tool", "feature": "Outline", "tool": {"do": "draw", "shape": "center_rectangle",
    "center": "origin", "corner": [30, 10], "width": "= params.plate_length", "height": "20 mm"}},
  {"op": "add_feature", "name": "Plate", "feature": {"kind": "extrude",
    "profiles": {"sketch": "Outline"}, "distance": "3 mm"}},
  {"op": "add_feature", "name": "Cable hole", "feature": {"kind": "hole", "place": "position",
    "at": {"frame": "origin"}, "along": {"axis": "z"}, "diameter": "6 mm"}}
]
```

Try it, write it, then make it longer:

```sh
rw part edit camera_plate @plate.json --dry-run
rw part edit camera_plate @plate.json
rw part edit camera_plate '[{"op": "set_param", "name": "plate_length", "value": "80 mm"}]'
rw part get camera_plate --outline
rw part measure camera_plate
```

`rw part measure` answers `1 body, 4715.18 mm^3, 80 x 20 x 3 mm`. Put it in the
body tube, check the rocket, and export it:

```sh
rw part place camera_plate --to body.mid --at mid --material cardboard
rw check
rw export stl exports/plate.stl --part camera_plate --placement print
rw export dxf exports/plate.dxf --part camera_plate
rw export step exports/rocket.step --assembly
```

A file has the values of the part's own document. If a component gives the part
values of its own, the export says so; add `--component` with the name of that
component to write the part with its values.

The rest of the commands:

| Command | What it does |
|---|---|
| `rw part list` | The project's parts and where each stands |
| `rw part build` | Builds parts you edited in a text editor, tries those that failed once more, and compares those of another kernel |
| `rw part names camera_plate` | The faces, edges and corners that can be named |
| `rw part render camera_plate` | A picture of the part, with no app open |
| `rw part import-body battery.step --dry-run` | What is in a STEP file |
| `rw cad doctor` | Whether custom parts work here |

Every kind of feature and every op has its own help, with an example:

```rw
rw part help
rw part help sketch sketch_constraints sketch_dimensions
rw part help extrude hole
```
