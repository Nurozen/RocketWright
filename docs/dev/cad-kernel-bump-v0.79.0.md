# The CAD kernel from v0.78.0 to v0.79.0

One release forward, moved by hand, as [cad-kernel-sync.md](cad-kernel-sync.md)
says. No part of the fixtures changed: same volumes, boxes and names, to the last
digit, and the same STEP and STL bytes. Nothing but five new fields and two rows of
a notice had to follow. Two kinds of part that no fixture has do change, both for
the better: see the upgrade report. Times are from an Apple M4 that other builds
shared.

| | Before | After |
| --- | --- | --- |
| Pin | `318a4414547e` | `5aa5a2321c2b` |
| The worker, with symbols | 214,575,776 bytes | 217,239,984 bytes, +1.2 % |
| The sled after one parameter, instructions of the worker | 8.05 × 10⁹ | 8.09 × 10⁹ in the gate, 8.23 in the evidence |
| Packages in `cad/Cargo.lock` | | the same; `scx-cadir-model` 0.1.0 is 0.5.0 |

## What changed upstream

719 commits touch files we keep. Upstream deleted 106 notes on changed results and
22 on its file format. Blends and offsets have 30 results each, exchange 12, make 11,
booleans 10, sketches 7 and splits 6. These mattered here:

- **Uprights between unequal rims** (#43664): several upright edges rounded after a
  top and a bottom rim of different radii lost too much.
- **A chamfer beside a short round** (#45330, `9408df1c0c`, `b585401be1`): on an edge
  between a flat wall and a round shorter than the chamfer it cut far too deep.
- **The document has new fields**: on `Feature` `piece_axes`, `equal_piece_by_place`,
  `geometry_face_names` and `link_face_numbers`; on `Split` `passed_by_once`.
- **A kernel can leave notes on a body**, which a feature then gives as warnings.
  Here a warning we do not know is an error. SolidCore leaves none.
- **Designs can run on a second kernel**, `scx`. It is not in what we build: only
  the values it exchanges, `scx-cadir-model`, and the program's own kernel is used
  when none is named.

## Expected, and what happened

Written down before the first build, from the notes and the diff.

| Expected | Happened |
| --- | --- |
| No new package, the same notice text | Yes. |
| The same toolchain, 1.100.1 | Yes. |
| Does not compile until the five fields are set | Set before the first build, which then compiled. |
| The three patches apply unchanged | Yes. `swept.rs`, which 0003 mends, changed in another function. |
| Nothing to follow in the ported files | Yes, see below. |
| The fixtures' fillets are not touched by #43664: none rounds uprights with rims in reach | Yes. |
| Trims kept as splines (#18923) move the last digits, and perhaps STEP bytes | Nothing moved, not a byte. |
| No name changes | None of 921. |
| New warnings from the kernel turn into errors | None came. |
| The words of a refusal change where there is no room but a size that fits | No test held on to one. |
| Nothing about chamfers | **Missed.** The notes say it, and it was not put on the list. Parts made for it showed the change. |
| A slightly larger worker, the same speed | +1.2 %, 0.5 % more instructions. |

## What followed, and how

| Upstream | Here |
| --- | --- |
| The new fields | `build.rs` and `shaping.rs`, each with the value that means "as before" |
| `scx-cadir-model` 0.5.0 (Apache-2.0, no dependencies, its NOTICE unchanged), the kernel's own version | `cad/Cargo.lock`, two rows of `NOTICE.md` |

`passed_by_once` is about a split by a face or a sheet. Ours are by a plane, so it
makes no difference.

Of the ported files `sketch_drag.rs` and `sketch_pattern.rs` did not change. Of
`sketch_modify.rs` nothing was taken over:

- a line that cannot grow itself goes on as another line, now held in line with it:
  ours has been from the start;
- Extend stops at a curve it only touches: ours does, through the kernel's own
  `intersections_within`;
- corners between projected edges break their link, trims are followed by later
  projections, copies of a pattern that stay are named, and infinite lines can be
  offset: our documents have no such links, patterns or lines.

## The gate

Against the evidence of v0.78.0, whole:

| Line | Result | Time |
| --- | --- | --- |
| `programs` | both built for v0.79.0 | 12 s |
| `rust` | needs 1.100; both toolchains are 1.100.1, as upstream's | 0 s |
| `licence` | no findings; none of 534 brand files is built from | 190 s |
| `size` | 217.2 MB, was 214.6: +1.2 % | 0 s |
| `agreement` | 5 parts, 921 names, all equal | 12 s |
| `upgrade` | 5 saved rows in 2 projects agree | 4 s |
| `rebuild` | 0.5 % more instructions, which decide on a loaded machine; 612 ms of processor time, was 1,244 | 16 s |
| `gold` | 12 of 12, 278 checks | 84 s |
| `workspace` | `check-fast` (2,149 Rust tests), `cad-test` (155), `cad-e2e` (17), none tried twice | 30 min |
| `features` | 27 kinds, 50 tests | 0 s |

Passed after 35.8 minutes. The load was 11 here and 42 when the old evidence was
written, so the halved processor time says nothing of the kernel. The new evidence
was written at a load of 21.

## The upgrade report

What a user's project meets when it is opened: the rows v0.78.0 saved, held
against what v0.79.0 builds (`rw part build`).

| Project | Part | Result | Volume, mm³ | Faces |
| --- | --- | --- | --- | --- |
| `night-launch-lit` | carrier | agrees | 42,410.6637 | 15 |
| | led | agrees | 82.2601776 | 13 |
| | light_strip | agrees | 1,316.16284 | 118 |
| | sled | agrees | 48,731.1191 | 49 |
| `night-launch-with-sled` | sled | agrees | 48,731.1191 | 49 |

Unchanged: five of five. Rebuilt with another result, or not built: none.

The fixtures do not have what the release says it mended, so that was tried apart:
parts built with the old programs and opened with the new. The saved numbers stay
until the user takes the new ones, and each of these says `differs`.

| Part | v0.78.0 | v0.79.0 | |
| --- | --- | --- | --- |
| Block of 40 x 30 x 20 mm, top rim rounded with 4 mm, bottom rim with 2 mm, then all four uprights with 4 mm | 23,161.95 mm³ | 23,175.58 mm³ | One upright alone takes 62.79 mm³ with both. Four now take four times that, and took 5 % more. |
| The same with one upright, with equal rims, or with uprights of 2 mm | | the same | |
| Chamfer of 1.5 mm on the edge between a wall and a round of 2 mm radius, 1.57 mm long | 12,110.17 | 12,161.33 | It was cut too deep. |
| The same, 2 mm | 12,059.17 | 12,150.08 | |
| The same, 3 mm | 11,913.46 | 12,107.29 | |
| The same, 4 mm | 11,709.46 | 11,921.95 | 9.1 mm of the wall were taken, now 4. The other side is [not right yet](cad-upstream-gaps.md#a-chamfer-longer-than-the-round-beside-it-has-unequal-sides). |
| The same, 5 and 8 mm | 11,447.18 and 10,310.64 | refused, with 4 mm as the size that builds | |

## The gaps, looked at again

All eight in [cad-upstream-gaps.md](cad-upstream-gaps.md) stay, and the chamfer above
is the ninth. Tried with the new worker beside the old: the second round on a 2 mm
wall is still refused at 1.5 and 3 mm, in the same words, and builds at 5.1; an M6
thread of 30 turns takes 17.5 and 19.5 s, and 18 with the old. Read only: the reader
of pointed noses still takes the middle point; the coil, thickening and what two
solids share have no change that closes theirs. The null read was not tried, as
nothing was built on Linux.

## Times

| Step | Time |
| --- | --- |
| The commits between the tags | 25 s |
| Kernel and worker, 5 jobs | 35 min |
| The eight quick lines of the gate | 4 min |
| The tests of `rw-cad` and the worker | 3.5 min: `rw-cad` was not changed after the build |
| Fixtures | 23 s |
| Evidence | 4 min with a CLI built again |
| The whole gate, `target/debug` from nothing | 36 min |

`make cad-bench ONLY=size,memory,bytes` gave the sizes and the memory now in
[cad-foundation.md](cad-foundation.md), and the same digests. The time budgets were
not measured again: the machine was busy, and the count of instructions says there
is nothing to find. The disk fell to 4.1 GB free while the gate ran.

## What a skill must do that the page did not say

All of it is in [cad-kernel-sync.md](cad-kernel-sync.md) now.

- The release notes are on the release's page and not in `README.md`, as the page
  had it. Without them the chamfer would have been missed, and it is the change a
  user is most likely to meet.
- "No fixture changed" is not "no part changes". For each result the notes call
  wrong before, of a feature we offer, make a small part with the old programs and
  open it with the new. It took ten minutes here and found both changes, and a gap.
- A clean gate says nothing of a result that is new and still wrong. Hold what
  changed against the size that was asked for, not only against the old number.
- When the packages did not change, compare versions all the same: a notice names one.
- Ask `upstream/git` only about the commits between the two tags (`git log
  <old>..<new>`). It has no others, and a search that leaves them ends in an error.
- `target/debug` may go before the whole gate when the disk is short. It was made
  again inside the gate's time.
