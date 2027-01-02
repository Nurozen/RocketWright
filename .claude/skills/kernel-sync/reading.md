# Step 2: what to read, and what to expect

`. $W/step.sh` first; `$R`, `up`, `$OLD` and `$NEW` come from it. A release has hundreds
of notes and up to 1,500 commits to files we keep. Do not read them all: read each
source below for the kinds of feature **we** have, which are the rows of
[docs/dev/cad-features.md](../../../docs/dev/cad-features.md) (its second column has
upstream's name of each, such as `Combine` for our `boolean` and `Coil` for `helix`).

`scripts/cad/fetch.sh --range` wrote to `$R`:

| | |
| --- | --- |
| `pending/` | upstream's reason for each changed result and each change of its file format, as the files were before the release deleted them |
| `still-pending/` | those in NEW that a later release will fold |
| `commits.txt` | the commits that touch a file we keep or ported from |
| `files.txt`, `diff.patch` | those files, and their difference, without lock files |
| `rust-toolchain.toml` | the compiler upstream builds NEW with |

`upstream/git` holds the commits **between the two tags and no others**. Ask it only
about `$OLD..$NEW`; a search that leaves them ends in an error [v0.79.0]. It has the files'
contents only as they are asked for, so `up grep` fetches them one by one and does not
end. Search `$R/diff.patch`, or `src/` once it is at NEW [v0.79.0].

## In this order

**1. The release notes.** They are on the release's page and nowhere in the repository:

```sh
gh release view $NEW --repo tangency-labs/solidcraft --json body -q .body >"$W/notes.md"
grep -niE 'wrong part|known problems|format' "$W/notes.md"
```

Read them for three things that no `pending/` file has to say:

- **Refusals that were lifted.** They stand under new features. Where a font has no bold
  the kernel began to fatten the letters; our test that it is an error failed, and
  nobody had expected it [v0.78.0].
- **What got worse.** Search for OLD's own number (`grep -nF "${OLD#v}" "$W/notes.md"`):
  "refused in some cases, where OLD worked", "refused again", and among the known problems
  "OLD kept it". Each of these that fits our kinds goes on the list and is made in step 7
  with both pairs. Then read its issue: others may have found more parts with the same
  cause, and where it is. No line of the gate saw that v0.78.0 refused the foot of a boss
  beside a pocket, which v0.77.0 built right [v0.78.0].
- **"Could give a wrong part"**, both the fixed ones and the known problems. Hold
  **every** entry against our kinds and give each that fits a line on the list. A
  chamfer that came out far too deep was in the notes, was left off the list, and is the
  change a user was most likely to meet [v0.79.0]. These lines are the work of step 7.

**2. The result counters and their reasons.**

```sh
up diff $OLD $NEW -- crates/kernel/src/result_versions.rs | grep '^[+-] '
find "$R/pending" -name '*.txt' | sed 's|.*/||; s|-.*||' | sort | uniq -c
grep -rliE 'fillet|chamfer|round' "$R/pending"
```

The first shows how often each family of operations changed: `make` (extrude, revolve,
sweep, loft), `boolean`, `blend` (fillet, chamfer), `offset` (shell, thicken,
offset_face, draft), `split`, `exchange` (STEP), `sketch`. The notes are named after the
family, but search for the feature's name all the same: a chamfer's note can be filed
under `offset`. Which commit brought a note, and so the change:

```sh
up log --full-history --no-renames --diff-filter=A --format='%h %ad %s' --date=short $OLD..$NEW \
  -- 'crates/kernel/src/result_versions/pending/<note>.txt'
```

**3. The format notes**, `$R/pending/crates/doc/src/format/pending/`. We do not save
upstream's documents, but a note often says which value of a new field keeps the old
behaviour.

**4. New fields and changed items of the crates we call** (`kernel`, `sketch`, `doc`,
and `kernel-api` under them):

```sh
up diff $OLD $NEW -- crates/doc/src/document.rs | grep -E '^(@@|\+ +(pub )?[a-z_0-9]+: [^=;]*,$)'
up diff -U0 $OLD $NEW -- crates/kernel/src crates/kernel-api/src crates/sketch/src crates/doc/src | grep -E '^(\+\+\+|[-+] *pub )'
grep -rnE '\b(Feature|Extent|SketchPoints|FeatureKind::[A-Za-z]+) \{' cad/crates/rw-cad/src
grep -rhE '^ *use solidcraft_' cad/crates
```

The first finds new fields. A field of a variant of `FeatureKind` has no `pub`, so the
second command does not show it. Each field of a struct or variant that `rw-cad` writes
out (the third command) must be set before the first build:
[moving.md](moving.md#new-fields). Of the second look for what `rw-cad` imports and is
gone or has other arguments.

**5. Warnings and words.** `rw-cad` turns every warning of the kernel it does not know
into an error (`HARMLESS` in `cad/crates/rw-cad/src/build.rs`). So look for new ones
[v0.79.0], and for refusals whose words changed, which tests of ours may quote:

```sh
grep -nE '^\+.*(warning|refus)' "$R/diff.patch" | grep -iE 'fillet|chamfer|shell|sweep|loft|thread|coil|split|draft|emboss|pattern|hole' | cut -c1-220
```

**6. The files we ported.** The right side of each line of
[third_party/solidcraft/PORTED.toml](../../../third_party/solidcraft/PORTED.toml):

```sh
up diff --stat $OLD $NEW -- $(sed -n '/^\[ported\]/,$p' third_party/solidcraft/PORTED.toml | sed 's/^"[^"]*" *=//' | grep -o '"[^"]*"' | tr -d '"' | sort -u)
```

Then the whole diff of each that changed.

**7. What our patches touch.**
`grep '^diff --git' third_party/solidcraft/patches/*.patch`, then
`up diff $OLD $NEW -- <file>` for each: did upstream mend the same thing, or move the
lines?

**8. The gaps.** For each entry of
[docs/dev/cad-upstream-gaps.md](../../../docs/dev/cad-upstream-gaps.md), whether a
commit touches what it names. Plan to try those that may be closed.

## The list

Write `$W/expected.md` with a line for each of these, and for each the reason and the
upstream commit or note it comes from. "Nothing" is an expectation too.

| | Say |
| --- | --- |
| Packages | new ones, their licences, those that only change version |
| Compiler | the same, or which |
| What will not compile | each new field, item or `match` |
| Patches | each: applies, must be remade, is no longer needed |
| Ported files | each: unchanged, to follow, not to follow and why |
| Volumes, boxes, centres of the fixture parts and gold parts | which may move, by how much, which way |
| Names | which may change |
| Refusals and warnings | lifted, new, other words, and which test may quote them |
| Parts the fixtures do not have | each "wrong before" of a kind we have, with the size it should have now |
| Size and speed of the worker | |

[v0.78.0]: ../../../docs/dev/cad-kernel-bump-v0.78.0.md
[v0.79.0]: ../../../docs/dev/cad-kernel-bump-v0.79.0.md
