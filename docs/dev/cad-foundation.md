# What the CAD kernel costs, and how fast it is

Custom parts are built by SolidCraft's kernel, SolidCore v0.79.0, compiled into a
program of its own, `rw-cad-worker`. This page has what that adds to a build, to
the download and to memory, whether its files are the same from one run to the
next, and how the time budgets of the parts stand. Every number is a report.
None is a gate.

`make cad-bench` measures again what is not a build time. Rewrite the numbers
here when the pin moves.

The Mac is an Apple M4 with 10 cores and 24 GB, macOS 26.2 (25C56). The Linux
machine is GitHub's `ubuntu-24.04` runner on x86_64, 4 cores. GitHub's `macos-15`
runner is a virtual M1 with 3. The Mac was shared
with other builds: where the clock matters, the load is given.

## Building it

| | macOS arm64 | Linux x86_64 |
| --- | --- | --- |
| Kernel and worker from nothing | 43 to 57 min on GitHub's `macos-15` | 15 to 28 min |
| Every kernel crate again, 5 jobs, a new pin | 35 min on the M4 at a load of 10 to 40 | not measured |
| A patch to one kernel crate | 18 to 23 min on the M4 | not measured |
| A change to `cad/` only | about 20 min on the M4 | 9 min 37 s |
| Nothing changed, `cad/target` from CI's cache | 6 min 1 s | about 3 min |

From nothing on the M4 it took 3 h 20 min, at a load of 100 to 300. That says
nothing of the machine. Most of a rebuild is one link: the kernel's code is
generated for the worker then (4,068 s of processor time in 18 minutes).
Everything outside `cad/` is built without the kernel and takes as long as before.

## The download

Without symbols, in bytes.

| | macOS arm64 | Linux x86_64 |
| --- | --- | --- |
| CLI before custom parts (`e7ab7e1f`) | 45,038,392 | 50,845,704 |
| CLI with them | 54,258,296 | 60,717,448 (`e2b87bb0`) |
| The worker beside it | 172,612,024 | 206,186,408 at v0.77.0 |

The kernel is not in the CLI. What it grew by is ours: the documents, the
session, the tools and the help. The worker's file is 217,239,984 bytes on
macOS with its symbols, and was 257,147,568 on Linux at v0.77.0.

## Memory

On the M4 the worker has 50 MB after one rebuild of the gold sled, 127 MB after
20 and 187 MB after 160, each with a new length (`make cad-bench ONLY=memory`).
It keeps the last 12 parts it built, 8 to 12 MB each, and of one part no more
than four versions; before that rule it was 197 and 290 MB. What still grows is
what the kernel remembers of its own checks. All of that has a limit upstream,
the largest being a million digests, about 50 MB. It levels off after some 500
rebuilds, near 250 MB.

A worker over its limit is replaced by a fresh one between two requests. The CLI
with the project open has 28 MB, 68 MB after the 160 edits. On Linux, before the
four-version rule, the worker had 149 MB after one rebuild and 295 MB after
twenty, and the CLI 137 MB. The limit is 4 GB
([environment.md](environment.md#the-cad-worker-cad)).

## The same bytes

On one machine, two processes with nothing kept from each other write the same
bytes for all five gold parts (the LED, the light strip, the carrier and the
sled as STEP and STL, the light assembly as STEP). On macOS the digests begin as
they did at v0.77.0:

| Part | STEP | STL |
| --- | --- | --- |
| LED | `e2d02cf59a65eef8` | `cf176619dcafe531` |
| Light strip | `8f2bb7bb5bc296a1` | `6d72b96de5a49514` |
| Carrier | `b7098445ccaeab06` | `619e6fe613bda1ee` |
| Sled | `962a282cf2fd52da` | `4805b8d51680d201` |
| Light assembly | `bf465e7cb003266c` | |

macOS on arm64 and Linux on x86_64 write the same nine. Nothing holds them to
it: a kernel that rounds differently on one system would show only here. The
kernel's tests hold both to the same volumes, boxes and names.

The `cad` job runs `scripts/cad/bench.py --only size,memory,bytes` on both
systems and puts the answers in its summary, which is where the Linux numbers on
this page are from.

## Whose parts they are

What builds a part has one name, `<tag>@<commit>+<patches>.<revision>`
([part-documents.md](part-documents.md), `cad/identity.rs`): the kernel's source, our
patches to it, and the number in `cad/RESULT_REVISION` for our own code. The CLI and
the worker must have the same one, a built part is kept under it, and a new row of a
part lock says it. Each of the three that changes makes every part come out of a new
build, once.

The rows under `fixtures/` were written before our own two were in the name, and say
`v0.79.0@5aa5a232...` alone. They are left so. What a fixture then does:

- **Opened with the worker**, each of its rows is taken for another kernel's: built
  again, compared, and found to agree. `part.list` says `waiting` and then `agrees`,
  the part is `current` all along, and nothing is written: the lock keeps its bytes.
  It cost 0.9 s for the four parts of `night-launch-lit` and 0.4 s for the sled of
  `night-launch-with-sled`, on the M4. The builds are kept in `.rw/parts`, so the
  next session compares without the kernel. The builds are not extra work either: a
  clone has no meshes, and they give it those.
- **Opened without a worker**, the numbers of the rows are used as before, and the
  parts are `waiting`.
- **Opened with the stand-in of the tests**, the parts are `current` and stay
  `waiting`. The stand-in says in each answer that it built nothing
  (`PartBuilt::is_made_up`), and an answer like that is held against no row: the
  numbers are the kernel's, the shapes are the stand-in's blocks.

`make cad-sync-gate` and the fixture's own check compare rows by the kernel's source,
without what is ours. Written anew by `scripts/fixtures/night-launch-lit.ts`, the rows
get the whole name, and then the evidence file has to be made anew as well, because it
has a copy of them.

## STEP without OpenCascade

A component that is not a custom part goes into a STEP file through OpenCascade
(the `step` feature). The same shapes can be lowered for this kernel
(`rw_solid::brep::lower`). The ten reference solids of the component export were
built that way and written by SolidCore, and OpenCascade 8.0.1 read them back. Ten
of ten pass: valid, closed, one solid, no edge with more than two faces, sizes
within 0.0001 mm.

| Solid | Volume, mm³ | Off the reference | Faces (reference) | Bytes (reference) |
| --- | --- | --- | --- | --- |
| `boattail` | 36,049.7757 | 0 | 4 (4) | 8,500 (9,274) |
| `body-with-tab-slots` | 143,684.4135 | 0 | 16 (16) | 46,015 (70,574) |
| `button-on-tube` | 145,388.4723 | 7e-10 | 10 (10) | 41,513 (41,105) |
| `fin-airfoil` | 23,018.7053 | -4e-6 | 4 (5) | 12,531 (19,438) |
| `fin-can-merged` | 196,247.1690 | 0 | 46 (46) | 99,583 (150,051) |
| `fin-with-tab` | 17,520.0000 | 0 | 10 (10) | 19,131 (29,530) |
| `nose` | 110,002.4109 | 0 | 7 (7) | 18,553 (15,246) |
| `ring-tangent-hole` | 33,910.3511 | 0 | 6 (6) | 13,463 (18,050) |
| `ring-with-vent-holes` | 30,253.5373 | 0 | 7 (7) | 19,222 (24,179) |
| `tube-flush-cut` | 144,564.2259 | 0 | 7 (7) | 19,372 (26,027) |

Two differ in kind. The ogive of the nose is a B-spline surface and not a surface
of revolution, and the airfoil is one B-spline face where the reference has two.
The kernel also reads the ten files OpenCascade wrote, the nose with
[a patch](cad-upstream-gaps.md#a-pointed-nose-in-a-step-file-is-not-read). The
test `the_kernel_makes_the_reference_solids_of_the_step_export` repeats it.

Leaving OpenCascade out would take 12,358,016 bytes from the CLI on macOS and
14,327,680 on Linux, about a fifth of it. What it would cost is that an
export of the rocket then needs the worker.

## The time budgets

R11 of the specification. Measured with `make cad-bench` on the M4 with the
optimised build the app ships (`make bin-shipped`) at v0.77.0, at a load of 7 to
8. Times are the middle of the runs and the worst, in ms; the processor's time is
the CLI's and the worker's. The bench refuses to time a CLI built for testing,
wherever it was copied to: the session in it takes five to ten times as long,
and R11.2 reads 1,131 ms with it, 1,032 of them the CLI's.

| Budget | Clock | Worst | Processor | Allowed |
| --- | --- | --- | --- | --- |
| R11.1 A frame of a dragged corner, 100 curves and 150 constraints, asked and answered | 6.3 | 9.0 | 0.6 + 4.8 | 33 |
| R11.1 The same with 200 curves and 300 constraints | 10.1 | 14.9 | 0.8 + 8.4 | |
| R11.1 The solver's part of it, 220 entities and 140 constraints | 4.1 | 8.0 | | 33 |
| R11.1 The same where every plate shares what is dragged | 3.9 | 10.2 | | 33 |
| R11.2 The gold sled after one parameter | 429 | 517 | 98 + 404 | 1,500 |
| R11.5 Ten operations on the sled in one call | 485 | 647 | 73 + 534 | 5,000 |
| R11.6 Opening a rocket without parts | 30 | 46 | 17 | |
| R11.6 With ten custom parts, opened before | 130 | 136 | 125 + 27 | 3,028 |
| R11.6 With ten, a fresh clone | 1,451 | 1,610 | 129 + 2,125 | 3,028 |
| R11.6 With ten, without their locks | 2,700 | 2,700 | 480 + 2,276 | |

Each line of R11.1 is 600 frames, its worst the 95th of 100, without the page's
drawing. The first two are from the question on the session's pipe to the answer
on it, a frame as the page sends it (`part_sketch` with the name of the
drawing). The solver's part is the worker's test `the_frame_rate_of_a_drag`; at
a load of 15 to 28 it was 17.3 ms at most. R11.3 (hovering) and R11.4 (orbiting)
are the page's and are not here. R11.2 and R11.5 end when the mesh file is on the
disk and read, and have the picture an edit answers with in them: before there
was one, the CLI's share of R11.2 was 38 ms.

The load is most of what differs from run to run, in the processor's time too. At
13, minutes later and with the same programs, the middles were 513 ms (R11.2),
1,206 (R11.5) and 2,449 (R11.6, a clone); while another build ran, R11.2 was 686
to 714. Compare two versions side by side and not with this table.

A clone has the locks of its parts, so the rocket is right at once, and nothing
they are drawn from. The filler has the missing meshes made before it looks at
the solids, starting from the last part, while whoever opened the project has
them made from the first by the other worker. Without that the two workers built
the same parts twice (7.5 s at a load of 24 to 33, with 7.4 s of the worker's
time). Parts without a lock are built one after another; that happens once, for
whoever commits the lock.
