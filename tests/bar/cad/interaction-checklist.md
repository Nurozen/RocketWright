# Interaction checklist (bar B3)

Behaviours the Parts workspace must show. They are adapted from eighteen rules observed in Onshape's
public help (the notes and images are maintainer-only and not in this repository), restated for RocketWright, plus rules that come from RocketWright's own shell and its agent. Each item is one
checkable behaviour: a scripted test drives the app with visible controls and asserts it. An item
passes or fails; there is no partial credit. Colours are RocketWright tokens, not the reference
product's: "accent" is the teal accent, "muted" the secondary text colour, "warn" amber, "error" the
error red.

## Sketching

- **K01** Choosing Sketch asks for one plane and accepts a default plane, a planar face of the part,
  or a mate frame. On acceptance the sketch toolbar replaces the feature toolbar and the 3D model
  dims behind the sketch plane. `Shift+S` starts a sketch.
- **K02** A sketch has Confirm and Cancel. Confirm keeps the sketch as a feature. Cancel discards
  what was done since it opened and shows a notice with a Restore action that brings it back.
- **K03** While a line, rectangle, circle, arc or slot is being drawn, its size is shown live, and a
  value field appears when the shape is placed. Typing a number, a number with a unit, or an
  expression that names a parameter dimensions the shape; carrying on without typing leaves it
  undimensioned. `Tab` moves between the fields of one shape.
- **K04** Constraint state is shown by colour on the geometry: under-constrained in one colour,
  fully constrained in another, and conflicting in error red, with a legend in the sketch. The
  count of remaining degrees of freedom is shown as a number and reaches 0 exactly when everything
  is in the fully constrained colour.
- **K05** Hovering a sketch entity shows only that entity's constraint glyphs. A "Show constraints"
  toggle shows all of them. Selecting one glyph and pressing `Delete` removes that constraint.
- **K06** A constraint can be applied either way round: pick the constraint and then the entities,
  or select the entities and then the constraint.
- **K07** While drawing, moving near existing points and edges highlights them and a glyph by the
  cursor shows the constraint that will be inferred (coincident, horizontal, vertical, parallel,
  perpendicular, tangent, midpoint). Holding `Shift` suppresses inference.
- **K08** `D` starts Dimension. Picking one or two entities and clicking places the label and opens
  its value field; `Enter` accepts. Double-clicking a placed dimension reopens it. A dimension that
  would over-constrain the sketch is offered as a driven (reference) dimension instead of failing.
- **K09** A conflicting or unsolvable sketch names the constraints in conflict in a list; choosing
  one highlights it in the sketch. The last solvable state stays on screen.

## Selecting

- **K10** A click selects; a second click on the same entity deselects it; clicking further
  entities adds them without a modifier key.
- **K11** Clicking empty space, pressing `Space`, or choosing Clear selection from the context menu
  deselects everything.
- **K12** A box dragged left to right selects only what lies fully inside it; a box dragged right to
  left selects everything it touches. The two boxes look different.
- **K13** Hovering a face, an edge or a vertex highlights exactly that entity and a tooltip names
  it in words ("Battery walls · outer face"), never by an internal id. Faces, edges and vertices can
  each be picked. With the cursor over stacked geometry, a key steps through the entities behind the
  cursor, nearest first.
- **K14** The context menu on a face, an edge, a feature or a part lists only actions that apply to
  that thing.

## Features and history

- **K15** Double-clicking a feature in the feature list opens its dialog with its current values.
  Rename edits the name in place without opening the dialog.
- **K16** The rollback bar can be dragged to any position in the feature list; the viewport shows
  the part as it stood there and later features are shown as suppressed. With the bar selected the
  up and down arrow keys move it one step. "Roll to here" and "Roll to end" are in the context menu.
  Rolling back changes nothing in the saved part and adds no step to the design history. A feature added
  while rolled back is inserted at the bar, and the bar moves to just after it.
- **K17** Features can be reordered by dragging. A reorder that breaks a later feature is applied
  and the broken feature is marked, with its reason; nothing is silently dropped.
- **K18** Selecting a face or a body highlights the feature that made it in the list, and selecting
  a feature highlights its faces in the viewport.
- **K19** A feature dialog shows a live preview of the result while values change. The tick or
  `Enter` commits; `Escape` cancels and leaves the part unchanged. A depth or distance can be typed
  or dragged by a handle in the viewport.
- **K20** A failed feature is marked in the list, and a control at the top of the list shows the
  number of failed features and filters the list to them. A feature whose picked faces or edges can
  no longer be found says how many are missing and is never rebuilt on a different face or edge by
  guessing.
- **K21** An error message says what is wrong in the user's terms and what would work, with numbers
  where the kernel gives them ("Radius 1 mm is too large for the 1.8 mm wall. It builds at 0.9 mm.").
- **K22** Parameters are listed in a table with name, value and unit. Editing a value rebuilds the
  part. A field anywhere in the workspace accepts an expression that names parameters of the part
  or of the rocket.
- **K23** Shortcuts: `L` line, `R` rectangle, `C` circle, `A` arc, `D` dimension, `T` trim,
  `Q` construction geometry; `Shift+E` extrude, `Shift+W` revolve, `Shift+F` fillet; `F` fit view,
  `N` view normal to the picked face; `M` measure. A shortcut sheet lists every shortcut. None of
  them fires while a text field has focus.

## Measuring and viewing

- **K24** Measure reports, for the current selection: length of an edge, radius or diameter of a
  round edge or face, area of a face, distance and angle between two entities, and volume, mass
  and centre of mass of a body. Values follow the project's display units.
- **K25** The view cube sets standard views; a section toggle cuts the part or the rocket on a
  plane the user can move.

## RocketWright's own rules

- **K26** Undo and redo in the Parts workspace are the app's design history: each committed sketch,
  feature, parameter change or placement is one step, undone and redone by the usual controls.
- **K27** A custom part appears in the rocket's component tree with a "Custom" mark, can be placed
  from the Assembly tab by picking a face, an axis or a mate frame on another component, and shows
  the resulting change in mass, centre of gravity and stability, and whether it interferes with
  anything, without leaving the tab.
- **K28** A change made by the agent appears as steps in the design history and as features in the
  feature list, marked as the agent's. Each step card in the conversation shows what was expected
  and what was measured.
- **K29** If the agent changes a part while the person has a sketch or a feature dialog open on
  that part, the person's draft is kept, marked as out of date, and can be re-applied or discarded.
  The agent is told the person is editing.
- **K30** Every action available in the Parts workspace by pointer is reachable by keyboard, and
  every control has an accessible name.
