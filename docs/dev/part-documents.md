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
parses and that its own parameters exist; the session finds the values.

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

## In the project

A part document is a source file: snapshotted, undone, formatted, watched and
protected from exports. It is not in `TomlStore::sources`, so model patches do
not reach it and `model_hash` does not depend on it. Reports leave it out of
their inputs and name `parts/parts.lock.toml` instead, which says what was
built. The WASM preview does the same: it is given the lock and drops part
documents without reading them.
