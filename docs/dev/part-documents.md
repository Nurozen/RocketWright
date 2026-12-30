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
  change a saved part, and a kernel's own default is never relied on.
- **One text per document.** Fixed key order, one spelling for a unit, one line
  for each sketch item and reference. `rw fmt` and every edit write that text,
  so a changed number is one changed line. Comments stay beside what they were
  written on; comments inside `[features.record]` do not.
- **Ids are given once.** `f3`, `l12`: letters and a number from the document's
  `next_id`, which only rises. Persistent names of faces are made from ids, so
  an id used again would silently mean another face. Ids of sketch items are one
  namespace per sketch.
- **Two hashes.** `content_hash` covers everything but records and comments;
  `record_hash` covers the records. A record is what the adapter noted about a
  feature when it built it; writing one must never make the part look edited.
- **Persistent names are opaque.** `{ face = "...", label = "..." }`: only the
  adapter reads the name. The label is for people, as things were when it was
  picked.

## Expressions

The language is the rocket's (`rw_model::expr`), read with other roots
(`Roots::Part`): `params.x` is the part's own parameter, `rocket.params.x` and
`c.<id>.<field>` are the rocket's. The document only checks that an expression
parses and that its own parameters exist; the session finds the values and
sends the worker a number for each (`rw_part::worker::PartSource`).

## The feature table

`def.rs` has one row for each kind of feature: its fields with type, unit,
default, limits, and the options they depend on. The parser, the formatter, the
JSON Schemas (`feature_schema`, `add_feature_schema`) and dialogs read the same
rows. To add a kind, add a row and a line in `kinds!`; to add an option to an
existing kind, give it the default that keeps the shape of parts already saved.
`tests/document.rs` then tries every option of every row against the parser and
the schema.

## What is an error, and when

`parse` refuses a file whose meaning is unclear: an unknown kind or field, a
missing field, a bad unit, a duplicate id, a reference of the wrong type, a
sketch item that is not there. `PartDoc::check` finds what reads well and does
not build: a feature that was deleted or comes later, a missing parameter, a
number out of range. Such a part is still held and can be edited, because
deleting a feature others use must not lock the document. `project_validate`
reports both. The codes are `RW-E070` to `RW-E079`, in `rw_part::diag` to keep
them out of the WASM build.

## The part lock

`parts/parts.lock.toml` says what was built. RocketWright writes it and people
commit it, so a machine with no kernel, the WASM preview and a past step all
have the numbers. Code: `rw_model::parts`. An evaluator reads the lock and
never a part document.

- **A header for each document**: its two hashes, the default of each
  parameter as an expression, and `uses`, everything else its shape depends on:
  rocket expressions its features read, `component:<id>` and `part:<id>`.
  `PartDoc::lock_header` makes it. What only a parameter's default reads is not
  in `uses`; the value of the parameter tells.
- **A row for each set of values** in use: bodies, volume, area, centre,
  inertia at 1 kg/m^3, box, mate frames, how many persistent names there are and
  their hash. SI, rounded, so that noise does not change the file.

A row is found by its **key**: a hash of both document hashes, every parameter's
value, every expression in `uses`, the shape and place of every component
(`shape_digest`), and the key of every part it is made with. If something of it
changes, the key is another one, there is no row, and the part is `pending`. An
older row is never shown in its place. Whatever is added to a document that the
shape depends on has to reach the key: a new kind of reference to something
outside the document goes into `lock_header` and `Resolver::inputs`.

Three identities, one job each:

| | Made from | Says |
|---|---|---|
| build key (`build_key`) | the row key and the kernel's pin | which cached result this is |
| project revision (`project_revision`) | every source text, every library file a part uses | whether a planned change is out of date |
| part revision (`part_revision`) | the document, its records, its current row | whether this one part has changed |

The row does not depend on the pin, so an updated kernel leaves a project's
numbers alone until somebody accepts new ones.

When a build adds records, the row is filed under the key of the document that
holds them.

## In the project

A part document is a source file: snapshotted, undone, formatted, watched and
protected from exports. It is not in `TomlStore::sources`, so model patches do
not reach it. `EvaluatedModel.parts` has each part's status, key and row, from
the lock; `model_hash` leaves them out, so editing a part that is not in the
rocket keeps its runs. Reports leave part documents out of their inputs and
name the lock instead. The WASM preview does the same: it is given the lock and
drops part documents without reading them.

The commands that read and edit parts (`part_*`, `rw part`, and `export_file`
with `part`) are in `session/parts/`; their types are `rw_api::parts`. What a
caller is told is made from the definitions here and never written twice:

- `part_help` prints the fields of a kind from its row of the feature table,
  the fields of an op from its Rust type, and an example (`document/example.rs`)
  that a test applies.
- Names and labels come from the worker and are opaque. A command compares them
  and returns them; it never takes one apart.
- An id is assigned by the session (`id_prefix` and a number), so an op names
  what an earlier op of its call made by the name it gave.

When a part is built, and what happens when that fails:
[project-session.md](project-session.md#custom-parts-sessionparts).
