# Part documents

`parts/<id>.part.toml` holds a custom part: parameters, an ordered feature
list, and looks. Code: `crates/rw-part/src/document/`. Worked examples:
`crates/rw-part/tests/data/`.

The format is RocketWright's own. Nothing of the CAD kernel's is in it: no type,
name or data shape. The kernel's adapter builds its document from this one each
time, so a file outlives any one kernel.

## Rules a change must keep

- **Every option is written.** `format()` writes each field that applies, with
  its default when nobody chose one. A default that changes later must not
  change a saved part, and a kernel's own default is never relied on. A field
  added after parts were saved is marked `.later()` in `def.rs` and is left out
  at its default, which keeps those parts' text and hashes: for such a field the
  default is what a missing one means, and must never change.
- **One text per document.** Fixed key order, one spelling for a unit, one line
  for each sketch item and reference. `rw fmt` and every edit write that text,
  so a changed number is one changed line. Comments stay with what they were
  written on: a feature or sketch item by its id, a reference by what it names,
  a look through `PartDoc::paint` (change `appearances` in no other way). What
  was written inside something that gets one line, such as a
  `[[features.entities]]` table, goes over that line. Only comments inside
  `[features.record]` are not kept.
- **Ids are given once.** `f3`, `l12`: letters and a number from the document's
  `next_id`, which only rises. Persistent names of faces are made from ids, so
  an id used again would silently mean another face. Ids of sketch items are one
  namespace per sketch.
- **Two hashes.** `content_hash` covers everything but records and comments;
  `record_hash` covers the records. A record is what the adapter noted about a
  feature when it built it: which of several bodies has which name, which way an
  edge or a round face points that gives the feature a direction, and where the
  edges were that a sketch projects and holds something beside (`seen`).
  Writing one must never make the part look edited.
- **Persistent names are opaque.** `{ face = "...", label = "..." }`: the
  adapter makes the name and finds the thing by it. The label is for people, as
  things were when it was picked. A name says which body a face is on
  (`f10:top&f10`) only while another body has one that was made the same way, as
  the two sides of a split and two outlines of one sketch have. So a name that
  was stored before there was another, or while there was, still finds its face,
  and is not the same text as the one the face has now. `rw_part::looks` alone takes names apart, to
  find the copies of a face (see Looks).

## Expressions

The language is the rocket's (`rw_model::expr`), read with other roots
(`Roots::Part`): `params.x` is the part's own parameter, `rocket.params.x` and
`c.<id>.<field>` are the rocket's. The document only checks that an expression
parses and that its own parameters exist; the session finds the values and
sends the worker a number for each (`rw_part::worker::PartSource`).

Reading and working out an expression are calls in calls, and a stack that runs
out ends the program with everything else it was doing. So `expr.rs` has a limit
for each way to go deeper: 64 parentheses, signs, powers or calls in one another
and 500 operators in one expression (`RW-E040`), and so much of a chain of values
that read one another (`RW-E046`). A test holds them to a small stack; a new kind
of expression has to count too.

## The feature table

`def.rs` has one row for each kind of feature: its fields with type, unit,
default, limits, and the options they depend on. The parser, the formatter, the
JSON Schemas (`feature_schema`, `add_feature_schema`) and dialogs read the same
rows. To add a kind, add a row and a line in `kinds!` (`def/shaping.rs` holds
those of shell, sweep, loft, split, transform and delete body, and
`def/finishing.rs` those of the kinds after them); to add an option to an
existing kind, give it the default that keeps the shape of parts already saved,
and mark it `.later()`.
`tests/document.rs` then tries every option of every row against the parser and
the schema.

Some rules a row cannot say; the adapter checks them and refuses the feature:

- A **sweep**'s path is one open chain with an end in the plane of the profile.
  The kernel would also sweep a profile beside its path, and make another shape.
- A **loft**'s section is a whole sketch with one outline, or, first or last, a
  sketch point. No sketch is used twice, because a side is named after a curve
  and its sketch.
- A **split** gives the body's name to the side its plane faces. The kernel gives
  it to the larger side, which a changed size turns round.
- A **transform** turns first and then moves. It moves bodies only: a sketch or
  frame that lies on one follows it when it comes later in the list.
- A **variable fillet**'s start is a corner, and each edge begins at its end
  nearest to it; an edge as near with one end as with the other is refused.
- A **thicken** takes curves of one sketch, or faces of one body. Its sides are
  named by the first curve as it was drawn, or by the material.
- A **thread**'s face is within half a pitch of the thread's own size, and it has
  60 turns at most when it is modelled. The kernel would move a face of any size to
  it. A cosmetic one has the same rules but for the turns.
- An **emboss**'s sketch lies on its face, or touches it when it is round, and
  every outline is wholly on it.
- A **helix** winds one outline that stays on one side of the axis and lower than
  the pitch. The kernel would wind one turn into the next.

[cad-features.md](cad-features.md) says what of the kernel's makes each kind, and
which test holds it to a closed form.

A regular polygon is not a kind of entity but lines, construction circles
and constraints (`RegularPolygon::draw` makes them), so nothing that reads a sketch
has to know of it.

## What is an error, and when

`parse` refuses a file whose meaning is unclear: an unknown kind or field, a
missing field, a bad unit, a duplicate id, a reference of the wrong type, a
sketch item that is not there. `PartDoc::check` finds what reads well and does
not build: a feature that was deleted or comes later, a missing parameter, a
number out of range. Such a part is still held and can be edited, because
deleting a feature others use must not lock the document. `project_validate`
reports both. The codes are `RW-E070` to `RW-E079` and `RW-W079`, in
`rw_part::diag` to keep
them out of the WASM build.

## The part lock

`parts/parts.lock.toml` says what was built. RocketWright writes it and people
commit it, so a machine with no kernel, the WASM preview and a past step all
have the numbers. Code: `rw_model::parts`. An evaluator reads the lock and
never a part document.

- **A header for each document**: its name, which a component that places the part
  goes by when it has none of its own (`EvalComponent.name`), its two hashes, the default of each
  parameter as an expression, and `uses`, everything else its shape depends on:
  rocket expressions its features read, `component:<id>`, `part:<id>`,
  `body:<id>@<digest>` and `font:<path>#<digest>`. `PartDoc::lock_header` makes it, but
  for the last two, whose digests the session adds (`refreshed`). What only a parameter's default reads is not
  in `uses`; the value of the parameter tells.
- **A row for each set of values** in use, the document's own and those each
  component gives it: bodies, volume, area, centre,
  inertia at 1 kg/m^3, box, mate frames, looks, how many persistent names there
  are and their hash. SI, rounded, so that noise does not change the file.

A row is found by its **key**: a hash of both document hashes, every parameter's
value, every expression in `uses`, the shape and place of every component
(`shape_digest`), and the key of every part it is made with. If something of it
changes, the key is another one, there is no row, and the part is `pending`. An
older row is never shown in its place. Whatever is added to a document that the
shape depends on has to reach the key: a new kind of reference to something
outside the document goes into `lock_header` and `Resolver::inputs`. The same
goes for a component: fins say no radius, the producer finds it on their body, so
what it finds it from is in `shape_digest` and in the key of a face
(`solid_digest`) too (`ground`).

Three identities, one job each:

| | Made from | Says |
|---|---|---|
| build key (`build_key`) | the row key and the pin of what built it | which cached result this is |
| project revision (`project_revision`) | every source text, every library file a part uses | whether a planned change is out of date |
| part revision (`part_revision`) | the document, its records, its current row | whether this one part has changed |

The pin is `<tag>@<commit>+<patches>.<revision>`, as
`v0.79.0@5aa5a232...+579d1e6c2bee.1`: the kernel's source, 12 hex digits of a hash
of our patches to it (`third_party/solidcraft/patches/`), and the number in
`cad/RESULT_REVISION`, which says what our own code makes of a part. `cad/identity.rs`
reads the three, for the worker and for the CLI, so the two also refuse each other
when one of the three differs. `cargo xtask cad-identity` prints it. **Raise
`cad/RESULT_REVISION` in every commit to `cad/crates/` after which some part, its
names, its features or its mesh comes out as anything else**; without that, a
project goes on with what an older build made of its parts. Nothing can check
that no part changed, so `make cad-sync-gate` lists the commits since the last time.
A row from before the last two were in the pin has `<tag>@<commit>` alone. It is
taken for another kernel's, like any other pin that is not this one.

The row key does not depend on the pin, so an updated kernel leaves a project's
numbers alone until somebody accepts new ones. Each row another pin made is built
again and compared ([project-session.md](project-session.md)); what differs is told
and nothing is written.

When a build adds records, the row is filed under the key of the document that
holds them.

## Fonts

A text is set in `Liberation Sans`, which the worker has in it, or in a font file of
the project, `lib/fonts/<name>.ttf` or `.otf`, named by its path. The file is a
library file like a motor: listed by `library_search` (`kind` font), pinned in
`[lib.sha256]`, and not used when its hash is another one. Its bytes go to the worker
in the payload of every request about a part that names it (`MadeWith.fonts`,
`SolveSketch.fonts`), the way those of a STEP file do, and its digest is in the
key. The adapter (`cad/crates/rw-cad/src/fonts.rs`) refuses every other name, and a
letter the font does not have: the kernel would take one from the computer, and the
part would come out differently on the next. `bold` is refused for the same reason
where the font has no bold letters and no weight axis, and `Liberation Sans` is one
regular file. `italic` is never refused: the kernel slants a font that has none.

## Looks

`[[appearances]]` of a document gives a look to bodies and faces: `on`, and
`color`, `roughness`, `metalness`, `transmission`, `refractive_index`, `tint`,
`emission`, `emission_strength`. A component's `appearance` has the same fields
(`types::Appearance`). Code: `crates/rw-part/src/looks.rs`.

- **The document names one, the row names all.** A look for a face is also for
  its pieces, on both sides of a split as well, and for every copy a pattern
  makes of it; a look for a body is for the copies of the body. `looks::land` puts them on the built part, and the row
  has the result in `looks`: names of bodies and faces, and the whole look of
  each. So one recess of a light strip is named in the document, and the row has
  as many as the count says. The later entry wins.
- **The session does it, not the CAD worker**, from the names in the worker's
  answer (`PartBuilt.bodies` and `named`). It rests on how the worker spells
  names, listed at the top of `looks.rs`. If the worker changes the spelling of
  a copy, that file changes with it. A face without an exact name gets no look
  of its own.
- **A look for something that is not there** is a warning (`RW-W079`), and the
  part still builds.
- **What is drawn** is worked out by `components::appearance::face`: the look of
  the face, what it leaves out from its body, and the rest from the component's
  `appearance`, its preset and its material.
- **It is a fact about the document**, so changing a look changes the key and
  asks for a build, but no number of the row.
- **A 3MF of the part** has the colour of each triangle
  (`ThreeMfObject.colors`, in the core specification's `basematerials`), when
  the document gives any look. It is `color`, never `emission`: a print has no
  light of its own. The appearance of a component is not in it, because the file
  is of the document and not of one place it is used.

## In the project

A part document is a source file: snapshotted, undone, formatted, watched and
protected from exports. It is not in `TomlStore::sources`, so model patches do
not reach it. `EvaluatedModel.parts` has each document's status, key and row at
its own values, from the lock; `model_hash` leaves them out, so editing a part
that is not in the rocket keeps its runs. Reports leave part documents out of their inputs and
name the lock instead. The WASM preview does the same: it is given the lock and
drops part documents without reading them.

## In the rocket

A component of `type = "part"` places a document: values for its parameters
(`params`), and a stated `mass` for each copy if there is one. Code:
`rw_model::parts` (`placed.rs`) and `rw_model::PlacedPart`.

- **A component looks its own row up**, at the values it gives. `EvalShape::Part`
  has the document, the values, the status, the key, and the numbers of the row
  without the kernel's pin. So `model_hash` changes with the numbers of a part
  that is placed, and not with who built it, nor with a part that is not.
- **Without a current row there are no numbers**: no size, no material mass
  (`RW-W151`), and what is attached to it sits as if it had no length. A
  document that is not there (`RW-E080`), a parameter it does not have
  (`RW-E081`), or a value that cannot be read leaves the component without a key.
  It never falls back to the part at its defaults.
- **Order.** A key may depend on the shape and place of other components, and a
  row gives a part its length, which moves others. `place_order` places what a
  part is made with, and what cuts that, before the part. A part made with
  something that hangs on it is `cyclic` (`RW-E082`). `shape_digest` is read
  while components are placed and again from the finished model; both must see
  the same, or a component and its document disagree on one key.
- **Where it sits.** Its own +X is aft, its own X axis is the component's axis,
  and `fore` is the fore side of its box. `PlacedPart::pose` is the only place
  that says so; mass, geometry and exports go through it. On the outside of a
  body its axis lies on the surface, with +Y outward. Nothing attaches to its
  inside or outside: a component attached to its `aft` is in the same tube.
- **A mount** (`mount.rs`) replaces that place. It makes a frame of the part
  come to lie on a frame of something else, then moves, turns and flips the part
  in it. The result is `PlacedPart.mount.pose`, on the first copy of what holds
  the part, before `attach.spin` and `instances`; `radial` is 0, and `x_fore`
  and `x_aft` are the ends of the turned box. `attach` still says what the part
  belongs to: its bay, its copies in a cluster, its parent. A pose is part of
  the shape digest of a mounted cutting tool, so a tool that is turned makes
  another key. The sine is our own, because both evaluators must reach the same
  bits.
- **A mount can have to wait** for the row of the part, of the part it is on, or
  of the face it is on. Then it has no pose, the part sits where `attach` alone
  puts it, and the check says so (`RW-W153`). `place_order` puts the target of a
  mount first; two that wait for one another are `RW-E083`.
- **A named face of a typed component** has its frame in the lock, `[[faces]]`,
  under a digest of that component's solid with everything that cuts it, told
  from its fore end. So the row holds while the component moves and not when it
  changes. `Rocket::faces` lists the rows the mounts ask for, and the session has
  them measured where it brings rows (`settle.rs`, `measure_faces`). It drops
  those nothing asks for when it next writes the lock. A face the component does
  not have leaves the mount waiting, and the edit that made it says which names
  there are (`no_such_face`).
- **`parent`** in a value of the component is the component `attach.to` names.
  `parent.length` and `parent.bore` are read from the fields as written, not
  from the finished parent, so that a part's values are known before anything is
  placed. Any other field of the parent is `c.<id>.<field>`.
- **Mass** is volume times density, or the stated mass, for one copy, before the
  copies are placed. `override.mass` is that of all copies. The inertia of the
  row is scaled by the mass.
- **What it is left out of**: aerodynamics (`RW-W152` for one that is outside),
  `cut` (`RW-E057`), overlap and protrusion (it is no ring about the axis; it
  does take its volume out of a recovery bay), and the thin-wall check. It is
  not exported with the rocket's own parts but by its document, and an `.ork`
  file has a mass object in its place.

The commands that read and edit parts (`part_*`, `rw part`, and `export_file`
with `part`) are in `session/parts/`; their types are `rw_api::parts`. What a
caller is told is made from the definitions here and never written twice:

- `part_help` (`session/parts/help.rs`) prints a line for each field of a kind
  from its row of the feature table, the fields of an op from its Rust type, and
  an example (`document/example.rs`) that a test applies. A model reads it at
  every use, so a test keeps each topic under 6,000 characters: what few uses
  need goes under a topic of its own (`MORE`). `topics` takes several in one
  call; a note that holds for more than one of them is then in the top `notes`,
  once, so keep a note that several kinds share word for word the same.
  `schema: true` adds the JSON
  Schema, which the app server asks for because the dialogs are made from it.
- Names and labels come from the worker. A command compares them and returns
  them; it never takes one apart.
- Why a feature fails is the worker's to say, with the size that builds, and the
  Session passes it on as it is. The app reads the field and the size out of the
  hint (`featureText.ts`): keep its words when you change them in the worker.
- An id is assigned by the session (`id_prefix` and a number), so an op names
  what an earlier op of its call made by the name it gave.

When a part is built, and what happens when that fails:
[project-session.md](project-session.md#custom-parts-sessionparts).

## What the CAD worker can be asked

`rw_part::worker` has every request and what its answer means; how the program
is started and limited is in [environment.md](environment.md). This is what a
caller has to know beyond the types.

- **A request carries the whole part** (`BuildPart`), not a handle. The worker
  keeps the last few it built and finds them by the request, so asking about a
  part that was just built costs only the question.
- **`measure_part`** gives two kinds of distance between two round things.
  `distance` is wall to wall, and `axes.distance` is what a drawing gives for two
  holes: from axis to axis, with whether they are parallel. `round` and
  `other_round` are each one's axis and diameter; a cone's has no diameter, and
  of a ring `radius` is its tube's. Show the axis distance whenever it is there:
  a caller who has only the other adds the radii to it by hand.
- **`solve_sketch`** solves one sketch without building the part. It takes the
  feature as an edit gives it, and the number of every value by its place in the
  feature (`dimensions/0/value`): the Session evaluates expressions, the worker
  never does. `part`, cut short before the sketch, is needed only for a
  `projected` entity or a `pierce`.
  - `rules` says of each constraint and dimension whether it holds, contradicts
    others or repeats them, `free` what can still move, `status` the worst of it.
    Of a conflict every rule that takes part is marked, which the solver does not
    say: it names those it left unmet. `sketch/fights.rs` takes rules away until
    what is left no longer fights, for each of those that were named. Each such
    question is a solve, and it ends after 120 of them with what it has. A built
    sketch that fails says the same.
  - Two lines that are to be square and are drawn along each other leave a solver
    where turning either way changes nothing. So do lines drawn square that are to
    be parallel, and a line through the middle of a circle it is to touch. When such
    a sketch does not solve, one of them is moved first (`Sketch::give_way`) and it
    is solved again, in a build too, so a document that was saved that way builds.
  - A line without a length runs every way, so the solver can meet two constraints
    that contradict each other by making a point of the line. That is a conflict
    here, and the positions in the answer are the drawn ones, unless one of the
    sketch's sizes asks for it: a slot may be 0 mm long.
  - A dimension holds a point on the side of an edge where it is drawn. When the
    edge is projected, it may have moved past the point since, so the side is read
    from where the edge was (`sketch/moved.rs`). `record` has that; it stays as it
    is until the sketch is drawn so that all it says holds, as a sketch is that is
    saved from a tool or a drag. A sketch without a record is read where the edge is.
  - An arc whose three points are fixed has its later end moved on to the circle
    through the other: nobody writes an arc to the last digit.
  - `unseen` has the `projected` entities that cannot be projected, each with
    the reason. The rest is solved without them, and without the constraints and
    dimensions on them. A build of such a sketch fails.
  - An edge is projected as what is seen of it: a round one on its side is a
    line, and one that is neither straight nor round is the kernel's own spline,
    with a start and an end that constraints can name.
  - It does not say where the sketch lies: `rw_part::plane`, or a build.
  - `regions.closed` are the regions, with the lists of ids a document's
    `profiles` takes, and `regions.faults` the loops that are open, cross
    themselves or enclose nothing.
  - A drag is the same request over and over with `drag` in it; the first starts
    from nothing and the others from the last positions, so `of` and `from` must
    stay as they were. It holds what is dragged and walks there, so the rest does
    not jump to another solution. Frames are answered without `regions`; ask once
    without `drag` when it ends. The worker keeps one sketch, so two people who
    drag two sketches through one worker each start from nothing on every frame.
    The Session's callers send the sketch once and then its name
    ([project-session.md](project-session.md), `part_sketch`).
    A frame does a counted amount of work and never looks at a clock; one that
    ran out on the way says `more`, and the same frame sent again goes on. Where
    the constraints are in the way, a frame of a large sketch moves only what is
    nearest to the pointer and says `more` too: send the frame again once the
    pointer rests, until it no longer does, and the whole sketch gives way.
  - `turned` lists the arcs whose `start` and `end` a drag has exchanged.
    Exchange them in the document as well when the positions are written down.
- **A DXF or an SVG** becomes ordinary entities, and nothing in the document
  says where they came from. `rw-project`'s `linework` reads both, from the
  published DXF Reference and SVG 2. An entity that an SVG declares as plain
  text is read, as Illustrator writes them; one that is not known matters only
  in an attribute that is read. Lines, circles, arcs and ellipses stay what they
  are. A Bézier within 5e-4 of its radius of an arc is an arc, because that is
  how other programs draw one. The error of theirs falls with the sixth power of
  the turn, so an arc of less than a quarter has to be that much nearer, down to
  what a spline keeps to; a gently bent curve is near to some large circle and
  would lie visibly off it. Any other, a B-spline and a piece of an ellipse
  become splines within 0.01 mm of the curve, or a thousandth of its size where
  that is less. That holds because `pen.rs` works out the same spline through
  points as the worker: change the two together. Ends within 1 µm are one point,
  so an outline is closed; an arc whose ends meet is a circle when it goes
  round, and what is shorter than that is left out and counted. More than 1,500
  curves, or 6,000 points on splines, are refused before they are worked out:
  one curve can hold the whole file, and the session waits for it.
- **`apply_sketch_tool`** draws a shape in a sketch or changes it by a tool. It
  takes what `solve_sketch` takes, the tool with what was picked for it
  (`SketchTool`), and the document's `next_id`; it answers the whole changed
  feature, to be saved as it is with the new `next_id`, the number of every value
  in it, what is new, changed and gone, and `solved`, the answer `solve_sketch`
  would give.
  - The tools are `draw` (every shape of `document::draw::NewShape`), `trim`,
    `split`, `extend`, `fillet`, `chamfer`, `offset`, `mirror`,
    `linear_pattern` and `circular_pattern`. A pick is an id, and a place where
    it matters which piece, end or side is meant.
  - A tool leaves entities, constraints and dimensions a person could have drawn
    and nothing else: a document has no relation that only the kernel knows. So
    an offset, a pattern and a rounded corner go on being what they are because of
    constraints and construction lines, and each can be edited afterwards. Where
    one number needs several dimensions they all have the text that was asked
    for; name a parameter in it and there is one place to change.
  - Nothing that was there moves. A change after which the sketch would not
    solve, or would solve somewhere else, is refused in words for the person who
    asked. Only `draw` works in a sketch that does not solve.
  - Refused because no plain curve is the answer: the offset of a spline or an
    ellipse, a trim of either, and a copy of a text or of a projected edge.
    `notes` says what was let go, a length that no longer holds for one.
  - The names of a sketch's sides come from its curves' ids. A trimmed curve
    keeps its id; of a curve cut in two the first piece does.
- **A build says how each sketch stands** in the report of its feature:
  `sketch` has the solved positions, the freedom, the state of every rule and
  the sketch's axes. `code` says what kind of failure a feature has
  (`FeatureReport.code`). A program decides by it; `message` is for people.
- **`check_plate`** says whether a body is a plate and how thick. Ask it before
  a DXF or an SVG: only of a plate does one outline say everything. `why` is
  written for people and can be passed on.
- **`outline_face`** gives a flat face as lines, arcs, circles and B-splines, in
  the axes of a sketch on that face, the outer loop first. For a plate ask for
  `Plate.face`. Nothing is sampled: a writer that has no splines (DXF R12)
  samples them itself, to its own tolerance. The order of the loops and where
  each starts are the kernel's, the same for the same part.
- **A component of the rocket travels as a program** (`ComponentShape`): the
  `rw_solid::brep::BrepProgram` that STEP export follows, turned into
  `SolidProgram` through `serde_json`, and for each copy the motion from the
  program's axes to those of the part that uses it. A build that names
  `{ component = "..." }` as a tool or as what a sketch edge is projected from
  needs that shape in `BuildPart.uses.components`; without it the feature fails
  with "not available for ...". The session sends each in the rocket's own axes
  (x aft from the nose tip), because the row of a part is for its values and not
  for one of its places: what a part is to meet of a component is drawn where
  that is in the rocket. The digest of the shape and its place is in the key of
  the row (`rw_model::parts`), so a changed tube builds the part again. The slots
  of fin tabs are in neither (`session/parts/shapes.rs`, `Taken`).
- **Another part, or a STEP file, is a tool too**: `{ part = "<id>" }` means a
  part of `BuildPart.uses.parts` or a file of `BuildPart.uses.bodies`, laid over
  the part's own axes. One id may not mean both. A used part is built whole, with
  the parts sent before it, the same components and the same files; when one of
  its features fails, so does the feature that uses it, because what is left of a
  part is not the part that was meant.
  - A file, and a font of a text likewise, goes in the payload of every request
    about a part made with it, not in the message: `Call::files` gives the order,
    `BodyFile::new` the digest that belongs in the build's key. The worker keeps
    what it read by that digest. Every request is made with `PartCache::request`,
    which puts the files there: the worker refuses one that comes without a file
    it names.
  - A face of a used part keeps the name it has there, `f7:clip/f2:side:c1`. A
    file has no history, so a face of it is named after its kind, its place and
    its size, `f7:battery/plane 1a2b3c4d`: in a new version of the file the faces
    that stayed keep their names, and a reference to one that moved is lost rather
    than given to its neighbour.
  - In a project the file is `lib/bodies/<id>.step`, a source like the documents
    ([project-session.md](project-session.md)). `PartDoc::lock_header` cannot tell
    a body from a part, so the session's `refreshed` writes `body:<id>@<digest>`
    in `uses` where a part is not there and a file is. That puts the contents in
    the key without giving the file to an evaluator, in the browser or here.
  - A `transform` whose `bodies` name a part leaves a copy of it as a body of its
    own, moved and turned as the transform says. A `projected` entity whose `from`
    is a flat face, of the part or of a component, takes the whole outline of it,
    `j1.1`, `j1.2` and on; its plane must be parallel to the face. Nothing may
    refer to one piece of an outline or to a wall made from it, so a profile of
    such a sketch is picked with `pick = "material"`, not region by region, and
    the reader refuses a constraint or a dimension on the outline.
- **`read_body`** says what is in a STEP file before a part is made with it: each
  solid with its volume and box, in mm whatever the file's unit, and how many
  faces lie on each kind of surface. A file with an open or an unsound solid is
  refused whole. The surfaces are the file's own, not a mesh of them.
- **`build_shape`** builds a component by itself: its bodies, the names of its
  faces and edges, and a frame for each face a mount can use. Send the shape in
  the component's own axes, from its fore end, and the frames are the rows
  `PartLock::put_face` keeps. `ComponentShape` lists the names a face can have.
  A fin's edge has none that lasts (`outline`), so nothing can refer to one
  piece of it.
- **`check_solids`** asks about parts and components where they sit
  (`SolidScene`: the parts, the shapes, and for each solid which of them it is
  and its pose). One request can hold many asks and gets one answer for each;
  what is built is kept, so asks may also be spread over requests to put a
  limit on each. It reports and does not judge: the checker has the limits.
  - `meetings`: apart, in contact, or the volume two solids share. Contact is
    not a finding. A lap of up to 1e-5 mm is contact: a frame is kept to 1e-6 mm,
    and the kernel has no volume for so little
    ([cad-upstream-gaps.md](cad-upstream-gaps.md)).
  - `bore_fit`: what is left between a solid and a bore's wall, below zero by how
    much it is too wide, and how far it reaches beyond the bore's ends. The bore
    is given in numbers, so the tube need not be built, and a stretch of a wall
    can be asked about as well as a whole tube.
  - `openings`: each round hole with what is in the way at either end, over the
    distance asked for. It is told by a pin a little thinner than the hole, so a
    part that only touches the rim covers nothing, and a hole that is only half
    covered counts as covered. The end of a hole is its mouth: past the cone it is
    sunk by, and a recess. A blind hole is covered by its own solid. A hole
    that is not round is not found.
  - `thinnest_wall`: measured on the solid, with the solid's box: from the faces
    straight in, and from the bottoms of grooves and pits, where no face looks the
    way the wall is thin, to the nearest other face. Not seen: a shaft that a sharp
    groove goes all round, across from groove to groove. A sharp edge is no wall,
    and neither is a tip, across itself; a web of no thickness is one of 0 mm.
  - What several bodies of one solid have in common is counted once. In the part
    itself it is not: its volume and mass are those of its bodies, and the build
    warns of each two that are partly in one place.
  - "Not checked" comes with a reason in each of these and is never a pass: a
    feature of the part fails, the component is not available, the kernel gives
    no answer or two that differ, or there is no round hole to look at.
  - The design check asks it, one thing at a time
    ([project-session.md](project-session.md#checking-solids)), and only for a hole
    that is wanted: every hole of one assembly took 108 s.
- **`export_solids`** writes the solids of such a scene as one STEP file, each at
  its pose in the numbers of its surfaces and named after its id; with ids that
  are the rocket's own and poses in the rocket's axes that is a section at its
  place in the design. The answer lists the bodies as they are in the file, to
  compare with what was asked for. A solid that cannot be built fails the whole
  file.
- **Triangles.** `chord` is how far a facet may be from the surface. The adapter
  cuts them itself (`cad/crates/rw-cad/src/facet/`), because no setting of the
  kernel's mesher keeps a grid off a round face: planes, cylinders, cones, balls
  and rings from their own numbers whatever feature made them (a loft between two
  circles is a spline to the kernel and a cone here), splines in coordinates that
  count facets, where a face that twists, as a square drawn into a circle does,
  has its corners close together only where it twists, and each cell is cut along
  the diagonal that is nearer to the surface. Nothing is divided along a straight
  direction. The volume is right
  to 0.09 % at 0.02 mm, for which a round wall is cut finer than `chord` alone
  asks; on a face that curves both ways the corners inside are moved off the
  surface instead, by less than `chord`, so that the facets are as much outside as
  inside. Corners on an edge are always on it.
  The work has a limit (`facet::Work`): a body that would take more than 60,000
  corners inside its faces, as a spring of a hundred turns does, is cut at twice
  the tolerance and so on, a build warns of it, and an export at that tolerance is
  refused. The limit is counted and not timed, so the same part gives the same
  bytes.
- **The stand-in** (`worker::double`) answers all of them with made-up shapes.
  `double::answer_to` takes any question about finished parts, so a program that
  plays the worker needs an arm of its own only for builds, which can hang or
  crash on request.

## In the app

The Parts page (`app/apps/web/src/pages/parts/`, state in
`state/slices/parts.ts`, `partFeatures.ts` and `partSketch.ts`) is shown unless
the `partsWorkspace` setting is turned off. Each of its actions is one `part.edit`, so
one step of the history.

- **Duplicate** has no op of its own. The page sends the ops that make the part
  again (`duplicate.ts`), in the order of the ids and spending the ids the
  original no longer uses, because the names of faces and edges are made of ids:
  a copy with other ids would refer to other faces. It is tried with `dry_run`
  first and refused if an id differs.
- **Axes.** The view is Y-up; a part's x, y, z are the world's x, -z, y. The
  view cube, the section plane and its position speak in the part's axes.
- **Rebuilds** keep the person's camera; only another part is framed afresh.
- **Picking** (`viewport/topoPick.ts`) works on the mesh file's faces, edges and
  corners, never on the drawn pixels. A lasting name is only a key: what the
  person reads is made in `topoWords.ts` from the label the mesh file gives a
  face and the names of the features. The mesh names the feature a face was
  drawn by; for a pattern's copy `part_names` says which feature made it.
- **Reading** compares `PartEntry.revision` and the state of `part.list` with the
  document on screen and asks `part.get` only where they differ, so a step of the
  history elsewhere, or a wait for a worker, costs the list alone (`isAsRead`).
  A mesh file that could not be had is asked for again with each reading, as one
  that is made again has the key it had.
- **The colours over the part** (`topoMarks.ts`) each have a role. While a round
  or a chamfer is tried, the edges of its faces that are turned from the eye are
  drawn wider (`turnedAway.ts`): on the far side of a wall little else shows.
  The words of a face stand off it, with a line to the pointer (`tipAt.ts`).
- **Writing** goes one edit after another (`inTurn` in `slices/parts.ts`), each
  with `if_revision` of the part as it is on screen (`send`). Of a part that
  somebody changed meanwhile nothing is written: the page reads it again, and a
  dialog or a sketch is then out of date with its values kept. Only when the end
  of a build changed the revision is it sent once more. Undo waits for every
  edit on its way, a page change only for a parameter's. What a dialog held when
  it was accepted is what is written: until the answer it is neither changed nor
  closed (`FeatureDialog.saving`), and it can be left for another part.
- **Unsaved work** (`unsavedParts`) is a dialog with something given in it or a
  sketch with something drawn, on screen or left on another part. The header,
  closing, switching and quitting go by it, and name it. It is never written for
  the person, and a page change inside the project keeps it. Fabricate and Quick
  export say that a file is without it.
- **A part of another CAD kernel** (`upgrade`): what is another in this version
  stands over the part, with "Use the new numbers" (`accept_rebuilt`) where
  `part.get` has `rebuilt`. One that agrees is told of in Measure only.
- **STEP bodies** (`BodiesDialog.tsx`) lists `part.list`'s `bodies` with the parts
  that use them and brings one in with `part.importBody`. The page picks the id,
  since a part's id is not free for a body, and a Boolean or a Transform offers the
  body among the parts.
- **Measure** asks `part_measure`; the page formats the answer and works
  nothing out. Two round things are told from axis to axis first. A document names no material, so a part is weighed as the
  component that places it, or as a material the person chooses.
- **Dialogs** are not written by kind. `featureForm.ts` reads the schema
  `part_help` gives of a kind when asked for it: the fields, their words, their choices and when
  each applies. A kind the document gains has a dialog without a change here,
  if its fields are of the types the form knows; one that requires another type
  is refused with the advice to ask the agent. What the schema's descriptions
  say is what the person reads, so word them for a person.
- **Rollback and preview** are dry runs of `part_edit` with `allow_errors`,
  the later features suppressed in the same call. Nothing is saved, and the
  shape is the session's. Only one dry run is on its way at a time, and values
  typed meanwhile are tried once, together. A feature whose outcome is the
  saved one is not in the answer: its saved state stands.
- **A dialog's picks** are made on the part before its feature, which is what
  the feature's references mean, while its result is what is drawn. A field
  that takes a curve or a point of a sketch has the sketches before the feature
  drawn over the view while it is the one being filled (`SketchPicks.tsx`).
  What has no lasting name cannot be picked, and the view says so.
- **A slow kind** (a modelled thread takes 10 to 60 s) keeps its dialog open to
  changes, with the seconds it has taken. What is typed meanwhile is tried next.
- **Moving and suppressing** a feature are sent with `allow_errors`: they are
  done, and the list marks what broke. Every other change that would break a
  feature is refused first, with a way to make it all the same.
- **Messages** of the session are for whoever sent the edit. `featureText.ts`
  takes out lasting names, field pointers and tool names, and finds in the
  kernel's hint the size that does build, so change the two together.
- **Handles** (`featureHandle.ts`) are found from what the form holds, not from
  the kind. The way an extrusion goes is read off the shape that was built.
- **Overlays** (hover, picks) have their own copies of the vertices: disposing
  of a geometry in `three/webgpu` deletes attributes it shares with another.
- **Whose work is whose** (`coedit.ts`). A feature is the agent's while the
  last step to make or change it was: origin `mcp`. What a step did to a part is
  read from the step (`HistoryStep.parts`), so the marks, and what a call
  expected and got, outlast a reload. For a step that does not say, one
  recorded before the session did or found when the project was opened, the page
  goes by what it saw: its own edits by their answers, an agent's by how the
  document differs from the one read before. Where it cannot be told, nothing
  is marked.
- **A dialog on a part that changed.** With nothing typed it follows the part.
  With something typed, or for a new feature, it is out of date
  (`FeatureDialog.stale`): nothing is tried or written until the person
  re-applies or discards it. An undo outdates it like anybody's change; only
  what the page itself writes does not. Dialogs of parts that are not on screen
  wait in `parts.drafts`, and an open sketch in `parts.sketches` by the same
  rules. What the page wrote is known by the revision in the answer, because the
  part is often read again only after something else was opened on it.
  `part.draft` tells the session which parts have one,
  so that an agent's edit of such a part says so (`draft_open`).
- **Sketch mode** (`pages/parts/sketch/`) keeps the whole drawing in the window
  and writes it with Confirm, as one step. Undo and redo go through the drawing
  while it is open. The page draws shapes itself, with the entities and
  constraints the worker's `draw` tool makes, because a pointer cannot wait for
  an answer; the other tools are a dry run of `sketch_tool` whose answer becomes
  the drawing.
- **Curves the page draws and curves it is given.** A spline is drawn by
  `sketch/spline.ts` from its points, by the rule the worker uses (cubic pieces
  by the length of the chords, free ends, or round without a seam), because
  they move while it is dragged and an answer comes later. Its test holds it to
  numbers of the worker's: change the two together. A text, and what is
  projected, are only ever drawn from the answer (`solved.drawn`). One edge that
  is projected is a line or a round curve that takes constraints; a text, or
  the outline of a face, is `whole` and takes none, as the reader has it.
- **A text is solved before it is added**, because a letter the font does not
  have makes the sketch fail. The font that comes with the CAD worker has no
  bold letters, so Bold is offered only for a font file of the project.
- **Projecting.** What is clicked is picked on the part as it is before the
  sketch. For a component of the rocket the page asks `component.outlines` once:
  every edge and flat face that can be seen on the sketch's plane, with its
  curves, and the reason for those that cannot. `outlineName` in
  `sketch/onBase.ts` puts the lasting names in words.
- **DXF and SVG** are read in the page (`sketch/files/`), from the published
  DXF reference and SVG 2. An agent's sketch tool `import` has readers of its
  own in the session, by the same rules: change the two together. Lines, circles,
  arcs, ellipses and splines through points stay what they are. A Bézier that
  is round to 5e-4 of its radius is an arc; any other, a B-spline and a piece of
  an ellipse become splines within 3e-4 of their size, and the form says how
  far off that is. Ends within 1 µm are one point. Nothing is constrained, and
  more than 1,500 curves are refused.
- **Who solves a sketch.** `part.sketch`, asked with the window's drawing. One
  that is not saved goes without `feature`, with the place it will get in
  `after` or `before`, so the first sketch of a part is solved as any other is.
  A tool is the same call with `tool`: the page draws on with `change.sketch`,
  and a tool that cannot work is a failed call whose message is shown.
- **A drag** sends one frame at a time, each for where the pointer is by then,
  and draws the answer at once. A frame is `{part, drawing, drag}`, with the
  name the last whole answer gave the drawing; on `not_found` that frame goes
  whole once more, and its answer has a name again. A frame's answer has no
  `free`, `rules` or `frame`: those of the last whole answer stay. Frames do not go through the store and are no
  render of React's: `sketch/paint.ts` moves the elements React drew
  (`drawOver`), by the same layout React draws by, and React catches up when the
  pointer lets go. Whatever a sketch shows that moves with its curves has to be
  moved there too. A frame that answers `more` is sent again only once the
  pointer has rested, because that search takes longer than a frame. A build
  without optimisation is many times slower at it: do not judge a drag by one.
- **What fights** is every rule the answer marks `conflicting`. Where none is
  marked and there is still no solution, the page shows `message`, with the ids
  in it put in words. An inferred constraint that turns out to say nothing new
  is taken out again.
- **Where a sketch lies** is the session's to say (`frame` of a sketch in
  `part_get` and of an answer of `part.sketch`). On a face that can take a
  build, so the page asks for it by itself: one `part.sketch` with `place: true`
  and nothing drawn in it, on opening, for another plane and for another
  revision of the part. Solving does not wait for it. Until it is there nothing
  is drawn, and the page says so once that takes a while. A plane that cannot be
  worked out fails that call; the sketch is then drawn on an empty sheet with
  the reason, rather than in a wrong place on the part.
- **Places of dimensions** are not in the document. They are found on each
  opening, outside the drawing, and one that is pulled stays only while the
  sketch is open.
- **"Agent is working"** shows while `ProjectSnapshot.writing` names the open
  part with origin `mcp`. The app server mirrors that from
  `rw://project/writing`: the page cannot find it out, because an agent's calls
  do not pass through the app server.
- **Snapshots** (`shell/Snapshots.tsx`) come from `snapshot.list`: the copies
  the session keeps from before an agent's turns
  ([project-session.md](project-session.md#people-and-agents-on-one-project-sessioncoeditrs-copiesrs)).
  A restore is a step of the history and a state of its own: Undo goes back to
  what it replaced. It deletes the parts made since, which the session asks an
  agent about and not a window, so the page tries it first (`dry_run`) and asks.
- **In the rocket's views** (Assembly, Components, Compare, thumbnails) a placed
  part is a node beside the typed components' (`viewport/assembly-model.ts`), so
  caps, picks and the exploded view need nothing of their own. The model has the
  pose, the size and the looks; the triangles come from `part_get`, or for a
  component with values of its own from a dry run with those values, and are
  taken only if the answer's numbers are the model's. A part without its shape
  is an amber box: at its size when it is built and the mesh is not on this
  computer, at the size last seen in the window while it waits for a build. The
  model has that size too (`last_box`), for a window that never saw the part
  built: the box of the kept row whose inputs are most like the component's. No
  mass, place or `model_hash` comes from it. `part_get` with `meshes: true` has
  the mesh files made again when the cache no longer has them, and so has a dry
  run of `part_edit` that the window sends. A
  box is never capped, and no thumbnail is kept of it. A face's look is a
  material group of the body's one mesh, which stays the closed solid a cut
  needs; a still's cut keeps the groups and adds the cap's.
- **Night** (Assembly, `viewport/night.ts`) is a render pipeline of its own over
  the same scene; the studio's is not touched, and what the two share (the
  lights, the environment, the strength of `emission`) is set when the look
  changes and put back as it was. An emitting face lights what is round it with
  one area light a copy of its part, hung from the part's mesh. The glow is
  drawn in a pass of its own, with opaque parts only: a clear part is drawn
  over what is inside it, so in the scene's own pass there is no emission left
  where the lights in a clear tube are. Look and brightness are the window's
  (`ui.look`, `ui.brightness`), never the project's.
- **A clear part drawn small** (a thumbnail) must not disturb the view: three
  keeps what is behind a clear part once for each target, but all at one size.
  `render/glassTargets.ts` gives each its own. Without it the view stops at the
  last frame it drew, with "Destroyed texture used in a submit" in the console.
- **The rocket's section** (Assembly) has the same position bar. The store keeps
  a share, -1 to 1, of how far the visible parts reach from the centre line, so
  it holds when the rocket changes. Each `AssemblyModel` owns its plane.
- **Fabricate** (`pages/fabricate/customPart.ts`) has a custom part or
  components, never both, because `export_file` takes one part by itself. The
  part is a document: every one is listed, placed or not, and a component that
  places one stands for it, with the document's own values. The rocket's hash
  says nothing of a part that no component places, so a dry run of a part is
  asked again after each step of the history; the approval is what guards the
  write. The engine lays a part on the bed when asked (`placement: print`, for
  meshes; the worker writes the STEP, and it moves nothing) and compares it with
  `bed`, or with the one of `[cad]`. It chooses no side to print on: down is
  down in the drawing. `export_preview` answers for a part as for components
  (`session/parts/preview.rs`) and files no row for it. So the panel offers the
  placement and the bed for STL and 3MF only, and never sends `print` with STEP,
  which the engine refuses. `ExportOut.threads` has the part's threads: one that
  is not `modelled` is in no file, and the panel, the result and Quick export
  say that it is still to be tapped or cut.

The Playwright specs `app/e2e/parts-*.spec.ts` and
`fabricate-parts-electron.spec.ts` run with the stand-in worker that
`make bin-doubles` puts beside the doubles CLI, or with the worker
`RW_CAD_WORKER` names, on a copy of night-launch. The stand-in's meshes carry
other names than its answers to `part_measure` and `part_names`, so what a
picked face or edge measures, or a fillet on one, is only looked at with the
real worker. `featureDefs.json`, which the unit tests build their forms from, is
`part_help`'s answer for the kinds whose forms they try. The test
`the_page_tests_have_the_forms_as_they_are` compares the two, and with
`RW_BLESS=1` writes the file again.

On the Assembly page (`app/apps/web/src/pages/assembly/`):

- **Placement** (`placement.ts`) is read from the sources, not from the
  evaluated model, so an expression survives being looked at. It writes
  `attach` alone where that says the same, and a `mount` beside it otherwise.
  What a mounted part is attached to decides what it is inside of, so it
  follows from what it is mounted on (`hostAnchor`).
  An attachment names anchors, and not all of those are frames (`nose.base`,
  `<tube>.inner`), and a part attached to a tube's outside keeps its own axes
  where one mounted there is turned a quarter about them. So the panel shows an
  attachment as an end and the distance from the axis, which a mount can say
  with the same pose.
- **What can be picked** (`viewport/mates.ts`): the computed frames of every
  component (ends, middle, axis, bore, outside) and the mate frames of placed
  parts. Each frame has to lie where the model puts a part mounted on it; the
  tests compare the two. So can any face of the rocket's own components
  (`viewport/componentFaces.ts`): `component.faces` lists them with a mesh in
  the rocket's axes, and the point that was clicked is looked up on that mesh,
  because the rocket that is drawn has no names. Each list takes the worker
  0.2 to 2 s, so they are fetched one at a time while picking is on, what the
  pointer is on first; until one is there, a click on that component means a
  frame. A face that is a frame too is written as the frame (`frameOfFace`): a
  tube's wall always, a flat end only for a part that goes by its own end,
  because the frame there lies along the rocket and the face's looks out of it.
  A face that is not `drawn` is only in the list.
- **A face just picked is not in the part lock**, which has only those a part
  is mounted on. `component.faces` measures every one (`measured`), and the page
  lends them to the preview core (`draft.lendFaces`), which then puts the part
  where the written one goes. Those rows are in SI and in the component's own
  axes; a face's `frame` is in mm and in the rocket's. A row holds for the shape
  it was measured on: until it is there, and for a component the draft changes,
  the part waits and the dry run has the numbers (`previewDeferred`). So it is
  with a part the draft changes a value of: the core has no solid for it, and a
  balance without it would pass for the rocket's.
- **Nothing is written** until the tick: the edits are one draft, and one step.
  Undo with the panel open takes the draft away and nothing else. A placement
  the model cannot be worked out with is refused. What saves a draft of another
  kind leaves this one (`draft.placement`) alone. A page change, an export or
  another part's Placement names it and asks. A direct edit (Units, a rename)
  is written beside it, and the placement is then tried on the rocket as that
  left it (`draft.rebase`), unless the edit moved or removed the placed part,
  which makes it out of date as another writer's would. While the tick's write
  is on its way, seconds when a face has to be measured first, the panel is off.
- **Interference and fit** are the check's `solids`. For a part that is being
  moved a second dry run asks for them (`model.patch` with `solids`), 4 to 20 s
  with the real worker, so only once the placement has stood still for
  `REST_MS`, and one at a time (`draft.compareSolids`). Until it answers, the
  page says that they are being checked and never repeats those of where the
  part was. Its `diagnostics` are then the whole list: a finding that stays can
  have other numbers, which the delta does not name. `pending` and `unavailable`
  are said too: neither is a pass. Nor is `done` for a part that is not built or
  not where its mount puts it: the report leaves it out without naming it, so
  the page goes by `RW-W151`, `RW-W153` and the errors at the part (`leftOut`).
- **Mass, centre of gravity and stability** come from the preview of the draft,
  or from the dry run where the preview has none. The change a placement made
  stays in the status line until the rocket changes again (`ui.placed`).
- **What is being placed is seen close up** while the section is on: the engine
  frames `state.focus` (the part and what it is on) instead of the rocket, and
  leaves `state.uncut` (the part and what is mounted on it) whole. Uncut parts
  hang from `AssemblyModel.whole`, outside the clipping group; whatever walks
  the drawn parts walks both groups. While a target is being picked the view
  is of the whole rocket again. The close view stays the large one: a rocket
  is twenty times as long as it is wide, so from nose to fins its tube is some
  30 px high, and whether a part is in the right place in it cannot be seen.
  `WholeRocket.tsx` has the rest in small at every size, with the balance and
  the way to all of it: a view this close has no station of its own to mark.
  In a small window it takes the gizmo's place too (`wholeSize`), and the
  gizmo goes under it.
- **The panel never lies over the rocket it is about.** It leaves the foot of
  the view free and scrolls in itself before it grows further, with the results
  always in sight. Where it does grow over the rocket, once an answer takes two
  lines or there is a finding to list, the camera frames again
  (`engine.makeWay`), unless the person has moved the view.
- **Nothing in the cut is whole without a word.** Packed soft parts and masses
  are drawn as their contents, which have no cut face (`CAP_PROXY_KINDS`), so
  while a part is placed they are in `uncut` as well, and the section bar names
  every whole part that is in the view.
- **Its names** (`viewport/callouts.ts`) are not laid out as the exploded
  view's are (`labels.ts`): the parts lie in one another, so the view looks
  for points where a click would find each part and a line may end only there.
  A name without a place is left out, with one exception: the part being
  placed is always named, over the rocket if there is no room beside it. Two
  small parts a few pixels apart can leave room for one line only, and that
  line is then the placed part's, whichever is shorter.
- **A cut wall is a few pixels thick**, so the hatch has its pitch in pixels
  (`HATCH_PITCH_PX`, set when the camera frames); one in millimetres was a row
  of dots at one size and stripes at another. A clear part has a plain cut
  face of its own, counted and drawn before the hatched ones.
- **A clear tube with a custom part in it is drawn as glass alone**
  (`clearTubeDetail`). The rods, nuts and end plates of `clearBayDetail` are
  decoration, and would run through a part that somebody designed.
- **In a cut rocket a face that gives off light is drawn in the light's own
  colour, deepened** (`lampColor`), and as light everywhere else. In the
  studio's light a lit white LED is as white as the strip it is on.
