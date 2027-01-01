# The CAD kernel from v0.77.0 to v0.78.0

One release forward, as [cad-kernel-sync.md](cad-kernel-sync.md) says. No part of
the fixtures changed: same volumes, boxes and names, to the last digit. But v0.78.0
refuses rounds and chamfers beside an upright pocket that v0.77.0 built right, and
can open a covered hole there without a message. No line of the gate saw it;
[patch 0004](../../third_party/solidcraft/patches/0004-upright-openings-together.patch)
mends it. What had to follow otherwise was four small things in `rw-cad` and a notice.
Times are from an Apple M4 that other builds shared, at a load of 20 to 40.

| | Before | After |
| --- | --- | --- |
| Pin | `9f5429a56d39` | `318a4414547e` |
| The worker, with symbols | 209,775,872 bytes | 214,575,776 bytes, +2.3 % |
| The sled after one parameter, instructions of the worker | 8.48 × 10⁹ | 8.05 × 10⁹, 5 % fewer |
| Packages in `cad/Cargo.lock` | 198 | 199: one more, `scx-cadir-model` |
| Local patches | 3 | 4 |

## What changed upstream

1,542 commits touch files we keep. Upstream deleted 313 notes on changed results
and 44 on its file format. Most results that moved are blends (103), then offsets
(90); extrudes and revolves have 26. These mattered here:

- **`scx-cadir-model`** is a new dependency of `solidcraft-kernel-api`: data types
  only, no dependencies of its own, Apache-2.0, with a NOTICE to pass on.
- **Openings beside a blend** (`4698eb9155`, "Merge #44200" with #44123 in it). In
  `cliff_opening` (`solidcore-blend/src/blend/fillet_executive/session/trim_at_creases.rs`)
  the walls of a slot or pocket now cut a blend together only where one of them
  leans. The comment there says that upright walls come to the same. They do not.
- **Shells** of domed and rounded tanks (`be198e6989`, `c4253e5a77`; #43217, #43423),
  and of a part opened at a rounded end (`00c0385dc5`; #42675, #43571).
- **Rounds**: an upright edge between two rims (#40503), a large one over a small
  one (`81774398df`, #42251), a funnel's (`c0c403ebe8`, #43921), and one over a low step.
- **Two chamfers** that meet past a narrow side (`c1e4b74996`; #40536, #42203).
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
| The three patches apply unchanged | Yes. `swept.rs`, which 0003 mends, changed for cones only; the nose still needs the patch. **Missed:** a fourth was needed. |
| Volumes move in the last digits, within 1e-7 | Nothing moved at all. |
| No name changes | None of 921. |
| A larger worker, the same speed | +2.3 %, 5 % fewer instructions. |
| Nothing about text | **Missed.** `a_text_is_set_in_a_font_file_of_the_project` failed: bold in a font without bold was no longer an error. The change is in the release notes under new features, not under changed results. |
| Nothing about what got worse | **Missed**, and it mattered most. The notes have it under "Refused in some cases, where 0.77.0 or 0.76.0 worked". |

## What followed, and how

| Upstream | Here |
| --- | --- |
| The new package | `cad/Cargo.lock`, a row in `NOTICE.md`, `LICENSES/Scx-NOTICE.txt` |
| The new fields | `build.rs` and `solids.rs`, each with the value that means "as before": a fixture's names and rows must not depend on the release. For `guessed_side_names` upstream would call that `true` on a sketch: it sets it in designs from before. It is `false` here. The switch decides whether a side drawn as several lines a hair off straight answers to all of their names or to one, and we read only the first, which came out the same with both |
| Bold in every font | `fonts.rs` still refuses it, now also where the kernel says the face would be fattened (`heavier`), and the test asks for both kinds of font. Whether users should get made-up bold is a product decision and is open. |
| Openings beside a blend | patch 0004, see below |
| The construction corner | `sketch_tools/corner.rs`, with the test `a_corner_between_construction_lines_is_construction` |

Of the ported files, `sketch_pattern.rs` did not change. Not taken over from the
other two: readings of driven dimensions (we put none in the solver), `EqualLineArc`
(never drawn here), what releases offsets and trims (relations our documents do
not have) and the uncertified convex offset (upstream's own relation).

Copying upstream's lock also took ten packages back to the versions upstream
tests with; ours had drifted to newer ones.

## Patch 0004

A chamfer of 4 mm round the foot of a square boss, 3 mm from a pocket 10 mm wide, was
built by v0.77.0 with the volume worked out by hand, 40,320.3333 mm³, and is refused by
v0.78.0: "the largest distance that fits is 3 mm". A saved part of that kind says
there that this CAD version makes something else of it: 39,600 mm³, without the
chamfer.

| Part | By hand, mm³ | v0.77.0 | v0.78.0 | v0.78.0 and patch |
| --- | ---: | ---: | ---: | ---: |
| Boss, pocket at 3 mm, chamfer 4 | 40,320.3333 | 40,320.3333 | refused | 40,320.3333 |
| The same, chamfer 6 | 41,283.0000 | 41,283.0000 | refused | 41,283.0000 |
| Boss, pocket at 1 mm, chamfer 2 | 39,765.6667 | 39,765.6667 | refused | 39,765.6667 |
| Two walls that meet, pocket, chamfer 4 | 41,042.1667 | 41,042.1667 | refused | 41,042.1667 |
| The same, round 4 | 40,685.2116 | 40,685.2116 | refused | 40,685.2116 |
| A covered boss with a hole, slot, chamfer 8 | 18,017.7533 | 18,017.7533 | **18,014.6117** | 18,017.7533 |
| The same, round 8 (size from #40740) | 17,292.6292 | 17,292.6292 | **17,292.0298** | 17,292.6292 |
| An upright corner over two foot chamfers, slot, round 3 (size from #42115) | 8,335.7096 | 8,335.7096 | refused | 8,335.7096 |

Then random parts: a wall, two walls that meet or a boss, one or two pockets beside the
foot, a blend of 1 to 7 mm. Right means the volume of the same part with the blend
made before the pocket, to 0.001 mm³ and a ten-millionth of it.

| 460 random parts | right | refused | wrong |
| --- | ---: | ---: | ---: |
| v0.77.0 | 397 | 55 | 8 |
| v0.78.0 | 241 | 211 | 8 |
| v0.78.0 and patch | 397 | 55 | 8 |

The first row and the third are the same parts with the same numbers, all 460. The
eight wrong ones are chamfers that come out too heavy, by the same in all three. In six
of them an upright pocket lies under the chamfer and is filled, which upstream has as
#36808. The other two have leaning pockets and are 1.6 and 3.6 mm³ too heavy.

None of these that v0.77.0 built right is lost with the patch, and everything else that
came right in v0.78.0 (the upgrade report) stays right. What it costs is a round over a
short tube beside an upright slot (#43900), which v0.77.0 refused and v0.78.0 alone
builds: it is refused as before.

Upstream knows the fault (#45055, #40740, both open when this was written) and says that
its repair cannot only drop the condition, because of #43900. For us that is no loss
against v0.77.0. The drafted comment is in
[cad-upstream-gaps.md](cad-upstream-gaps.md#a-blend-over-an-upright-pocket-is-refused-or-opens-a-hole).

The move was first made without this patch, and every line of the gate passed. Built with
the v0.79.0 worker of that time and our own checks in front of it
(`cad/crates/rw-cad/src/blend.rs`), the same 460 parts gave 241 right, 217 refused and 2
wrong; with the patch 397, 61 and 2, and the 397 are those of v0.77.0. Those checks refuse
six of the eight that are wrong, and every blend that covers a boss whole, so the two
covered bosses in the first table are refused here now.

## The gate

Against the evidence of v0.77.0, whole, before patch 0004. With the patch it passed
whole as well, with the same numbers for every part.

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

Small parts, made with the old programs and the new. All of these but the first two
rounds have a size worked out by hand or taken from upstream's note. The numbers are the
kernel's: our own checks (`blend.rs`) came later and refuse a few of these parts.

| Part | Asked for, mm³ | v0.77.0 | v0.78.0 |
| --- | ---: | ---: | ---: |
| Two chamfers of 1.43 mm past a narrow side | 4,651.5868 | 4,649.6134 | 4,651.5867 |
| A round of 4 mm over one of 2.5 | not worked out | 31,706.4085 | 31,706.4822 |
| A round of 6 mm over one of 2.5 | not worked out | 31,378.5120 | 31,378.6840 |
| An upright round of 5 mm between rims of 5 and 2.5 | 9,810.0358 | 9,808.6203 | 9,810.0358 |
| An upright round of 1 mm under a rim of 2 | 23,866.3264 | 23,866.2949 | 23,866.3264 |
| The same, 1.5 mm | 23,845.5855 | 23,845.5501 | 23,845.5855 |
| A domed tank, wall 5.5 mm | 11,131.8409 | 11,131.8409 | 11,131.8409 |
| The same, wall 6.4 | 12,227.7153 | 14,489.6620 | 12,227.7153 |
| The same, wall 7.9 | 13,682.9953 | 15,096.7120 | 13,682.9953 |
| A tank with a rounded edge, wall 3.1 | 16,607.3219 | refused | 16,607.3219 |
| The same, wall 5 | 23,718.3482 | refused | 23,718.3482 |
| A shell outside, opened at its round end | 5,716.3185 | refused | 5,716.3185 |
| The same to both sides | 5,015.0444 | refused | 5,015.0444 |
| A funnel's round of 3 mm | 130,221.3012 | 130,214.2870 | 130,221.3010 |
| The same, 2.5 mm | 130,194.4231 | 130,190.3640 | 130,194.4230 |
| A round of 0.75 mm beside a low step | 3,632.6478 | 3,632.4669 | 3,632.6478 |
| The same, 1 mm | 3,630.3944 | 3,629.8351 | 3,630.3944 |
| The same, 1.5 mm | 3,623.9564 | 3,621.9026 | 3,623.9564 |
| A STEP washer of 40 x 40 x 3, in inches, factor as a complex entity | 57,916,665 | **3,534.29** | 57,916,664.9 |
| A chamfer of 5 mm beside a round of 4.4 | 3,671.2265 | **3,342.5000** | **3,342.5000** |
| Upright rounds of 2 mm after rims of 2 and 4 | 23,365.1718 | **23,355.4357** | **23,355.4357** |

The last two are wrong in both. v0.79.0 mends the first of them
([its page](cad-kernel-bump-v0.79.0.md)), and the second is in
[cad-upstream-gaps.md](cad-upstream-gaps.md).

What a user meets: a saved part of one of the kinds that changed keeps its numbers and
says that this CAD version makes something else of it, until the new ones are taken.
The washer matters most, though such files are rare: the part grows to 25.4 times its
size in each direction, which is the size the file says.

## What upstream says is refused now, and was not tried

Each is rare in upstream's own counts, and none was looked for here beyond reading:
moving a face of an imported body of several touching solids (14 of 1,990, #44810) or
beside a fold almost in line (8 of 30,944, #44375), a cut that all but touches a
variable round (2 of 1,900, #44374), and a round on a low step a little over half its
height (#39142). A face of a turned spline moved by 0.005 mm or less can lose a crest
(#44991), where v0.77.0 was wrong by less. Blends on parts of 1 m and more (#41439) were
tried on 42 parts of 60 mm to 2 m and came out the same as before, and so did 24 circles
tangent to an ellipse (#43948).

## The gaps, looked at again

All eight in [cad-upstream-gaps.md](cad-upstream-gaps.md) stay. Tried with the new
worker: the second round on a 2 mm wall is still refused at 1.5 and 3 mm and
builds at 5.1, and an M6 thread of 30 turns still takes about 40 s on the busy
machine, as the old one does beside it. Read only: the reader of pointed noses,
the coil and thickening have no change that touches theirs. The search for the
distance and depth of two solids is partly new (`distance.rs`); whether it could
now tell a film from an overlap was not tried, nor was the null read on Linux.

The blend over an upright pocket is new there, and so are the upright edges after two
rims. The pointed nose and the surface that Thicken leaves were tried with upstream's
own program as well, and are as they were.

## For the owner to decide

- **Patch 0004** changes how the kernel cuts a blend, and upstream will mend it in
  another way. Without it the pin should have stayed at v0.77.0.
- **The comment for #45055** is drafted in [cad-upstream-gaps.md](cad-upstream-gaps.md)
  and not sent.
- **Bold without a bold font** is still refused. The kernel can thicken the letters.
- **STEP files in inches** of that one form come in at their real size, also in
  projects that are saved. Upstream keeps the old size in old designs. We have no mark
  that tells an old one, and the old size is wrong.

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
- Read the release notes for refusals that were lifted, next to `pending/`, and first
  of all for what got worse.
- Make some hundred parts at random with both versions where a kind of part got
  worse. This move passed every line of the gate and had lost 156 of 460 such parts.
- Set the new fields from the diff before the first build; each miss costs a try.
- Keep the old CLI and worker aside. They tell in a minute whether a difference
  is the kernel's.
- Compare times only with the old programs run in turn with the new, on the same
  machine in the same hour. What the worker has used when a project is shown is a
  cut through work that goes on behind it, and says nothing by itself.
- Leave `OUT` alone, or give it a short folder. In a long one the project's socket
  moves and `rebuild` says "the project did not open".
