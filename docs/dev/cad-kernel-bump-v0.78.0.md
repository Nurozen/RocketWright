# The CAD kernel from v0.77.0 to v0.78.0

One release forward, moved by hand, as [cad-kernel-sync.md](cad-kernel-sync.md)
says. No part of the fixtures changed: same volumes, boxes and names, to the
last digit. What had to follow was four small things in `rw-cad` and a notice.
Times are from an Apple M4 that other builds shared, at a load of 20 to 40.

| | Before | After |
| --- | --- | --- |
| Pin | `9f5429a56d39` | `318a4414547e` |
| The worker, with symbols | 209,775,872 bytes | 214,575,776 bytes, +2.3 % |
| The sled after one parameter, instructions of the worker | 8.48 × 10⁹ | 8.05 × 10⁹, 5 % fewer |
| Packages in `cad/Cargo.lock` | | one more, `scx-cadir-model` |

## What changed upstream

1,542 commits touch files we keep. Upstream deleted 313 notes on changed results
and 44 on its file format. Most results that moved are blends (103), then offsets
(90); extrudes and revolves have 26. These mattered here:

- **`scx-cadir-model`** is a new dependency of `solidcraft-kernel-api`: data types
  only, no dependencies of its own, Apache-2.0, with a NOTICE to pass on.
- **The document has new fields**: on `Feature` `complex_unit_factors`,
  `network_face_history`, `guessed_side_names` and `copy_places`; on `Extent`
  `profile_offset` and `to_guessed_end`; on `SketchPoints` `onto_face`.
- **Bold works in every font** (upstream's #5004): where a font has no bold the
  kernel fattens its letters. Before, it refused.
- **A corner between two construction lines is construction** (`3f7ae4fb29`), in a
  file we ported.
- **STEP files of others** are read better: an inch written as a complex unit is
  25.4 mm where it was 1 mm, and a slightly tapered cone is no longer taken for a
  cylinder.

## Expected, and what happened

Written down before the first build, from the notes and the diff.

| Expected | Happened |
| --- | --- |
| One new package, permissive | Yes. |
| Does not compile until the new fields are set | Set before the first build, which then compiled. |
| A `match` on the kinds of constraint misses the new `EqualLineArc` | No such `match` was hit. |
| The three patches apply unchanged | Yes. `swept.rs`, which 0003 mends, changed for cones only; the nose still needs the patch. |
| Volumes move in the last digits, within 1e-7 | Nothing moved at all. |
| No name changes | None of 921. |
| A larger worker, the same speed | +2.3 %, 5 % fewer instructions. |
| Nothing about text | **Missed.** `a_text_is_set_in_a_font_file_of_the_project` failed: bold in a font without bold was no longer an error. The change is in the release notes under new features, not under changed results. |

## What followed, and how

| Upstream | Here |
| --- | --- |
| The new package | `cad/Cargo.lock`, a row in `NOTICE.md`, `LICENSES/Scx-NOTICE.txt` |
| The new fields | `build.rs` and `solids.rs`, each with the value that means "as before": a fixture's names and rows must not depend on the release |
| Bold in every font | `fonts.rs` still refuses it, now also where the kernel says the face would be fattened (`heavier`), and the test asks for both kinds of font. Whether users should get made-up bold is a product decision and is open. |
| The construction corner | `sketch_tools/corner.rs`, with the test `a_corner_between_construction_lines_is_construction` |

Of the ported files, `sketch_pattern.rs` did not change. Not taken over from the
other two: readings of driven dimensions (we put none in the solver), `EqualLineArc`
(never drawn here), what releases offsets and trims (relations our documents do
not have) and the uncertified convex offset (upstream's own relation).

Copying upstream's lock also took ten packages back to the versions upstream
tests with; ours had drifted to newer ones.

## The gate

Against the evidence of v0.77.0, whole:

| Line | Result | Time |
| --- | --- | --- |
| `programs` | both built for v0.78.0 | 11 s |
| `rust` | needs 1.100; both toolchains are 1.100.1, as upstream's | 0 s |
| `licence` | no findings; none of 534 brand files is built from | 294 s |
| `size` | 214.6 MB, was 209.8: +2.3 % | 0 s |
| `agreement` | 5 parts, 921 names, all equal | 6 s |
| `upgrade` | 5 saved rows in 2 projects agree | 3 s |
| `rebuild` | 4.6 % fewer instructions, which decide on a loaded machine; 1,107 ms of processor time, was 803 | 22 s |
| `gold` | 12 of 12, 278 checks | 109 s |
| `workspace` | `check-fast` (2,149 Rust tests), `cad-test` (155), `cad-e2e` (17), none tried twice | 36 min |
| `features` | 27 kinds, 50 tests | 0 s |

Passed after 43.5 minutes. The load was 28.5 here and 11 when the old evidence
was written, so the processor time says nothing of the kernel. The new evidence
was written at a load of 42.

## The upgrade report

What a user's project meets when it is opened: the rows v0.77.0 saved, held
against what v0.78.0 builds (`rw part build`).

| Project | Part | Result | Volume, mm³ | Faces |
| --- | --- | --- | --- | --- |
| `night-launch-lit` | carrier | agrees | 42,410.6637 | 15 |
| | led | agrees | 82.2601776 | 13 |
| | light_strip | agrees | 1,316.16284 | 118 |
| | sled | agrees | 48,731.1191 | 49 |
| `night-launch-with-sled` | sled | agrees | 48,731.1191 | 49 |

The volumes are equal to the last digit. Old and new binaries side by side also
wrote the same STEP and STL bytes for the LED, the strip, the carrier and the
two sleds.

One thing could change for a user that no fixture shows: a part that cuts with
a STEP body whose file gives an inch as a complex unit. It was 25.4 times too small
and is now right, and its saved row will then say `differs`.

## The gaps, looked at again

All eight in [cad-upstream-gaps.md](cad-upstream-gaps.md) stay. Tried with the new
worker: the second round on a 2 mm wall is still refused at 1.5 and 3 mm and
builds at 5.1, and an M6 thread of 30 turns still takes about 40 s on the busy
machine, as the old one does beside it. Read only: the reader of pointed noses,
the coil and thickening have no change that touches theirs. The search for the
distance and depth of two solids is partly new (`distance.rs`); whether it could
now tell a film from an overlap was not tried, nor was the null read on Linux.

## Times

| Step | Time |
| --- | --- |
| Fetch and patch the new source | 28 s |
| Kernel and worker, 5 jobs | 36 min, 110 min of processor time |
| The worker again after a change to `rw-cad`, with its tests | 20 min |
| The tests of `rw-cad` | 3 min to run, 2 min 34 s to link |
| Fixtures, then evidence | 2 min each |
| The whole gate | 43.5 min |

`make cad-bench` at a load of 12 to 19 met its budgets but one: ten parts from a
fresh clone took 3,062 ms of 3,034. The old programs beside the new ones, at the
same load, take as long and miss it too, so it is the load. The times in
[cad-foundation.md](cad-foundation.md) therefore stay those of v0.77.0, from a quiet
machine; the sizes, the memory and the digests there are new, and the digests
did not change.

## What a skill must do that the page did not say

All of it is in [cad-kernel-sync.md](cad-kernel-sync.md) now.

- Write the fixtures first and the evidence after: the evidence copies their
  locks. The other order fails `make bar-cad-check`.
- Run `make cad-test` before the evidence. The quick lines passed while a test of
  `rw-cad` failed.
- Read the release notes for refusals that were lifted, next to `pending/`.
- Set the new fields from the diff before the first build; each miss costs a try.
- Keep the old CLI and worker aside. They tell in a minute whether a difference
  is the kernel's.
- Compare times only with the old programs run in turn with the new, on the same
  machine in the same hour. What the worker has used when a project is shown is a
  cut through work that goes on behind it, and says nothing by itself.
- Leave `OUT` alone, or give it a short folder. In a long one the project's socket
  moves and `rebuild` says "the project did not open".
