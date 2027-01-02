# The CAD kernel from v0.78.0 to v0.79.0

One release forward, as [cad-kernel-sync.md](cad-kernel-sync.md) says. No part of the
fixtures changed: same volumes, boxes and names, to the last digit, and the same STEP
and STL bytes. Nothing but five new fields and two rows of a notice had to follow.
Several rounds, chamfers and sweeps that no fixture has, and that v0.78.0 built wrong
without a message, come out right now, and some that it refused are built. A few
sizes of one kind of round that it refused are now built a little wrong: see the
upgrade report. Times are from an Apple M4 that other builds
shared.

| | Before | After |
| --- | --- | --- |
| Pin | `318a4414547e` | `5aa5a2321c2b` |
| The worker, with symbols | 214,575,776 bytes | 217,239,984 bytes, +1.2 % |
| The sled after one parameter, instructions of the worker | 8.05 × 10⁹ | 8.09 × 10⁹ in the gate, 8.23 in the evidence |
| Packages in `cad/Cargo.lock` | 199 | 199; `scx-cadir-model` 0.1.0 is 0.5.0 |
| Local patches | 4 | 4, the same |

## What changed upstream

719 commits touch files we keep. Upstream deleted 106 notes on changed results and
22 on its file format. Blends and offsets have 30 results each, exchange 12, make 11,
booleans 10, sketches 7 and splits 6. These mattered here:

- **Uprights between unequal rims** (`d9cacd189e`, #43957 for #43664): several upright
  edges rounded after a top and a bottom rim of different radii lost too much. Mended
  for uprights as large as the larger rim, or larger.
- **A chamfer beside a short round** (#45330, `9408df1c0c`, `b585401be1`): on an edge
  between a flat wall and a round shorter than the chamfer it cut far too deep.
- **A rim beside a hollow round** (`76456e0421`, #42123), **a round a hair too large** for
  both its wall and its floor (#43591), and **sweeps** with a short piece between two
  opposite turns (`c22b08a313`, #42999).
- **Lifted refusals**: a step's edge as high as its round (`a77e07a3d6`, #41316), and the
  foot of a wall beside a smaller chamfer (`daf2648ac2`, #2269).
- **A plain pin** between 0.00001 and 0.00002 mm thinner than its hole stands apart
  from the hole's wall (`3292ae9967`, #34750).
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
| The patches apply unchanged | Yes, all four, and all are needed: without 0003 and 0004 upstream's own program still has both faults. `swept.rs`, which 0003 mends, changed in another function. |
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
until the user takes the new ones, and each of these says `differs`, or that it cannot
be built and the size that fits.

| Part | v0.78.0 | v0.79.0 | |
| --- | --- | --- | --- |
| Block of 40 x 30 x 20 mm, top rim rounded with 4 mm, bottom rim with 2 mm, then all four uprights with 4 mm | 23,161.95 mm³ | 23,175.58 mm³ | One upright alone takes 62.79 mm³ with both. Four now take four times that, and took 5 % more. |
| The same with one upright, with equal rims, or with uprights of 2 mm | | the same | |
| Chamfer of 1.5 mm on the edge between a wall and a round of 2 mm radius, 1.57 mm long | 12,110.17 | 12,161.33 | It was cut too deep. |
| The same, 2 mm | 12,059.17 | 12,150.08 | |
| The same, 3 mm | 11,913.46 | 12,107.29 | |
| The same, 4 mm | 11,709.46 | 11,921.95 | 9.1 mm of the wall were taken, now 4. The other side is [not right yet](cad-upstream-gaps.md#a-chamfer-longer-than-the-round-beside-it-has-unequal-sides). |
| The same, 5 and 8 mm | 11,447.18 and 10,310.64 | refused, with 4 mm as the size that builds | |

That arc is 1.57 mm long. Past a longer one, and with other kinds, the kernel gives the
numbers below. Our own checks (`blend.rs`) came later and refuse some of these parts:
the long chamfers, the rim of the recess and the chamfers at both pins.
"By hand" is worked out without
the kernel, or taken from upstream's test where that says so.

| Part | By hand, mm³ | v0.78.0 | v0.79.0 |
| --- | ---: | ---: | ---: |
| A chamfer beside an arc 4.38 mm long: 4 mm | 3,708.3154 | 3,708.3154 | 3,708.3154 |
| The same, 4.3 mm | 3,698.0134 | **3,698.3985** | 3,698.0134 |
| The same, 5 mm | 3,670.0123 | **3,342.5000** | 3,670.0123 |
| The same, 6 mm | 3,618.8426 | **3,150.0000** | 3,618.8426 |
| The same, 8 mm | 3,462.2693 | **2,660.0000** | 3,462.2693 |
| Block 30 x 20 x 12, rims of 5 and 2.5, one upright of 5 | 6,530.4144 | 6,530.4144 | 6,530.4144 |
| The same, two uprights | 6,477.5325 | **6,466.1136** | 6,477.5325 |
| The same, four | 6,371.7687 | **6,348.9308** | 6,371.7687 |
| Block 40 x 30 x 20, rims of 2 and 4, four uprights of 4 | 23,175.5844 | **23,161.9543** | 23,175.5844 |
| The same, four uprights of 2 | 23,365.1718 | **23,355.4357** | **23,355.4357** |
| The last rim of a recess beside a hollow round (upstream's size) | 27,512.4818 | **27,512.3540** | 27,512.4818 |
| A sweep 10 mm wide round two turns (upstream's sizes) | 8,160.534 | **8,158.6941** | 8,160.5339 |
| The same, 15 mm | 11,867.641 | **11,831.7911** | 11,867.6407 |
| The same, 20 mm | 15,367.641 | **15,254.8882** | 15,367.6407 |
| The same, 25 mm | 18,660.534 | **18,427.9852** | 18,660.5339 |
| A round of 10 mm, its wall 9.999 and its floor 9.99 mm | 2,928.1027 | **2,928.1037** | 2,928.1027 |
| The same, wall 9.99 and floor 9.9 | 2,918.103 | **2,918.2023** | refused, 9.89 mm fits |
| The same, both 9.99 | 2,927.202 | **2,927.2027** | refused, 9.98 mm fits |
| A step of 0.5 mm with two rounds of 0.5 | 12,297.3116 | refused | 12,297.3116 |
| The same, 2 mm | 13,156.7021 | refused | 13,156.7021 |
| The same, 3 mm | 13,702.1548 | refused | 13,702.1548 |
| A foot round of 2 mm after a chamfer of 1 at the next wall | 18,176.7972, as in the other order | refused | 18,176.7972 |
| The same, chamfer of 2 mm | 18,190.8333, as in the other order | refused | 18,190.8333 |
| The crease of two slopes, rounded with 0.5 mm after the upright edge | 2,718.1007 | 2,718.1007 | 2,718.1007 |
| The same, before the upright edge | 2,718.1007 | refused | 2,718.1007 |
| Second round of 1.05 mm at a slope of 8° (upstream's size) | takes off 4.37 | **4.08** | 4.37 |
| The same, 1 mm after 1 mm | takes off 3.9723 | **3.7021** | **3.7021** |
| Slope 15°, 0.55 mm after 0.5 | takes off 0.9176 | refused | **0.9015** |
| Slope 18°, 0.58 mm after 0.5 | takes off 0.9580 | refused | **0.9453** |
| Slope 20°, 0.6 mm after 0.5 | takes off 0.9954 | refused | **0.9847** |
| Slope 21°, 0.62 mm after 0.5 | takes off 1.0513 | refused | **1.0427** |
| Two pins 2 mm apart on a round bar, 0.6 mm chamfer at both feet in one feature | 12,835.7163, as in two features | **12,834.0780** | **12,834.0780** |
| The same, 1 mm | 12,845.4372, as in two features | **12,840.2100** | **12,840.2100** |
| A pin 0.000015 mm thinner than its hole, joined to the plate | two pieces | **3,749.7754, one piece** | refused |

Then 120 plates made at random, with a boss, a pocket, a hole, upright rounds, rims,
feet and shells: 118 built and 2 refused, the same in both versions, all volumes to
0.0001 mm³.

Four of these matter:

- **The chamfer beside a short round** was the worst, 23 % too little material at 8 mm.
  It now ends where asked on the flat wall. On the round side upstream takes the arc as
  carried on, measures there, and lets the flat run on to the next face, so there it
  ends farther away: at 5 mm 5.05 mm from the edge, at 8 mm 9.65. Measured along the
  faces as they are, 5 mm would leave 3,671.2265 mm³. Upstream's rule stands in #45289
  and in its tests, and the numbers by hand above are worked out by it. We refuse a
  chamfer that takes the arc's far edge away, here from 4.3 mm on, or that ends more
  than a hundredth from where it was asked (`cad/crates/rw-cad/src/blend.rs`).
- **The pin.** From 0.00001 to 0.00002 mm of play all round a join took the pin for part
  of the plate. Now it says that the two do not touch, as v0.78.0 said already of a
  flanged or a flush pin with any play, and of every pin above 0.00002 mm. Up to
  0.000009 mm, and for a pin too thick, nothing changed. The old result counts as
  wrong here, since the pieces do not touch, and so not as a stop. The remedy is to draw the
  pin at the size of the hole.
- **The round a hair too large** left a ledge of at most 0.1 mm³ in the parts tried.
- **The slope** is the one thing that got worse: 1.8 % too little is taken off at
  0.55 mm and nobody is told, where v0.78.0 refused. 0.05 mm more is right. It is in
  [cad-upstream-gaps.md](cad-upstream-gaps.md).

## What upstream says is worse, and was not tried

- A later round is lost where an earlier one now rounds a corner that it had left out
  (#45384). v0.78.0 left such a corner out with a warning, and we take that warning for an
  error, so no part of ours can have been saved as sound with one. Upstream's own small
  design could not be rebuilt here to the end: both versions refuse one of its chamfers of
  10 mm.
- A sketch that projects a face with two equal holes can keep the old outline (#45331).
  We read a face's outline with code of our own (`rw-cad/src/place.rs`) and not with the
  kernel's link, so this was not tried.
- An offset of a spline wall beside a shallow groove (#44991, #45851), sheets thickened by
  two tolerances, and a chamfer with two distances beside a short round (#45355,
  6 of 1,940): only read.

## The gaps, looked at again

All in [cad-upstream-gaps.md](cad-upstream-gaps.md) stay but the upright edges after two
rims, closed for uprights as large as the larger rim. New there are the chamfer above,
the second round at a slope and two chamfers close together in one feature, which is
wrong in v0.78.0 as well. The blend over an upright pocket was tried with upstream's
own program: as it was. Tried with the new worker beside the old: the second round on a 2 mm
wall is still refused at 1.5 and 3 mm, in the same words, and builds at 5.1; an M6
thread of 30 turns takes 17.5 and 19.5 s, and 18 with the old. Read only: the reader
of pointed noses still takes the middle point; the coil, thickening and what two
solids share have no change that closes theirs. The null read was not tried, as
nothing was built on Linux.

## For the owner to decide

- **The slope.** Seven sizes that upstream lists, and four tried here, were refused and
  are now built up to 1.8 % of the round too small, without a message. We could refuse
  such a round ourselves, but have no test that tells a wrong one from a right one.
- **The pin with a hair of play** is refused in a join where it was taken before. It
  was not counted as a stop, for the reason above.
- **The lifted refusals** (the step, the foot, the crease) reach users. None of them was
  a refusal of our own.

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
- When our own number for a part differs from the kernel's, look up in upstream's issue
  how the size is meant: it measures a chamfer past a short round in another way.
- A part that was built only because the kernel took a gap for contact is no loss when
  it is refused.
- `up grep` fetches a partial clone file by file and does not end. Search `diff.patch`.
- Ask `upstream/git` only about the commits between the two tags (`git log
  <old>..<new>`). It has no others, and a search that leaves them ends in an error.
- `target/debug` may go before the whole gate when the disk is short. It was made
  again inside the gate's time.
