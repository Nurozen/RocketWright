# Where the CAD kernel falls short

Each entry says what is missing or wrong in SolidCraft v0.79.0, how RocketWright
gets by, and a report for upstream, drafted. None of them is filed: that is the
owner's to do. Look at each again when the pin moves, and take out the ones that
are closed.

| Gap | What a user meets | Draft |
| --- | --- | --- |
| [An upright pocket refuses the blend beside it](#a-blend-over-an-upright-pocket-is-refused-or-opens-a-hole) | nothing: patched here | a comment on their #45055 |
| [A pointed nose is not read](#a-pointed-nose-in-a-step-file-is-not-read) | nothing: patched here | a new issue |
| [A second round that ends on the first](#a-round-that-would-end-on-another-round-is-refused) | a refusal with a smaller radius that works | a comment on their #20515 |
| [A chamfer longer than the round beside it](#a-chamfer-longer-than-the-round-beside-it-has-unequal-sides) | a refusal with a smaller distance that works | none: upstream means it so, #45289 |
| [Small upright edges after two rims](#small-upright-edges-rounded-after-two-different-rims-lose-too-much) | a wrong part, without a message | none: their #43664 |
| [A second round at the end of a slope](#a-second-round-at-the-end-of-a-slope-takes-off-too-little) | a wrong part, without a message | none: their #45269 |
| [Chamfers close together in one feature](#chamfers-close-together-in-one-feature-come-out-too-narrow) | a refusal with a smaller distance that works | none: their #37481 |
| [A chamfer's face named after the next edge](#the-face-of-a-chamfer-is-named-after-the-next-edge) | nothing on the part itself; on a pattern's copy of it, that no feature can refer to these faces | a new issue, not yet tried with their program |
| [Thickening leaves the surface](#thickening-leaves-the-surface-behind) | nothing | a new issue |
| [A film too thin for the boolean](#what-two-solids-share-has-no-volume-when-it-is-thinner-than-1e-5-mm) | nothing: it is contact | a new issue, not yet tried with their program |
| [A null read in an unoptimised program](#a-fillet-reads-through-a-null-pointer-when-the-link-is-not-optimised) | nothing: the worker is optimised | not ready, see there |

## Trying a draft

Upstream asks for a script that its own program runs, so each draft has one and
says what it printed. `solidcraft-cli-<version>-<system>` is attached to each
release on GitHub; no build is needed:

    gh release download v0.79.0 -R tangency-labs/solidcraft -p 'solidcraft-cli-0.79.0-macos-aarch64.zip'
    solidcraft-cli eval repro.json

Try a draft that way before it goes into this page, and not only through our
worker: what looks like the kernel's fault may be ours (the last section has
three). The pointed nose, the second round and the thickening were tried with the
programs of v0.77.0, v0.78.0 and v0.79.0 and behave the same in all three. Upstream
wants to know that.

## A blend over an upright pocket is refused, or opens a hole

*Here:* `third_party/solidcraft/patches/0004-upright-openings-together.patch` takes one
condition out, so that it is as in v0.77.0. The tests
`a_blend_stays_open_over_a_pocket_beside_it` and
`a_blend_beside_a_pocket_keeps_a_covered_hole_closed` hold it: the first to volumes worked
out by hand, the second to our own refusal of a blend that covers a boss. v0.79.0 as
released still refuses the chamfer of 4 mm round a boss 3 mm from a pocket. Take the patch
out when their #45055 and #40740 are closed and both tests pass without it.

> **A comment for #45055: with the condition on leaning walls taken out of
> `cliff_opening`, 460 random parts come out as in 0.77.0**
>
> The guess in the first comment is right. We built 0.78.0 with one change: in
> `solidcore-blend/src/blend/fillet_executive/session/trim_at_creases.rs`,
> `cliff_opening` no longer returns `None` where no wall leans.
>
> 460 random parts: a wall on a floor, two walls that meet, or a square boss, with
> one or two pockets beside the foot, 77 of the parts with leaning ones, some with a
> small hole in the wall, and a round or chamfer of 1 to 7 mm. Right means the volume
> of the same part with the blend made before the pocket.
>
> | | right | refused | wrong |
> | --- | ---: | ---: | ---: |
> | 0.77.0 | 397 | 55 | 8 |
> | 0.78.0 | 241 | 211 | 8 |
> | 0.78.0 without the condition | 397 | 55 | 8 |
>
> They are the same parts in the first and the third row. The parts A and B of
> #40740 are right again (18,017.7533 and 17,292.6292 mm³), and so is the corner of
> #42115 with its slot in either wall. The funnels of #43921 keep their full round.
> What it costs is #43900, which is refused as in 0.77.0.

## A pointed nose in a STEP file is not read

*Here:* `third_party/solidcraft/patches/0003-step-read-pointed-nose.patch` mends
the reader, in the two places the draft names. The test
`a_pointed_nose_from_another_program_is_read` reads two noses OpenCascade wrote.

> **STEP: a face of revolution that reaches its axis is refused, or needs repair**
>
> *Reproduce.* This writes a hollow ogive nose with OpenCascade
> (`uv run --with cadquery==2.8.0 python ogive.py`). Then
> `solidcraft-cli eval ogive.step`.
>
> ```python
> import cadquery as cq
> from math import sqrt
>
> R = (27**2 + 150**2) / (2 * 27)  # the arc of a tangent ogive, 27 mm wide and 150 mm long
> c = 27 - R                       # its centre, on the far side of the axis
> i = R - 0.6                      # the inside of a wall of 0.6 mm
> tip = lambda r: sqrt(r * r - c * c)
> half = lambda r, z: (c + sqrt(r * r - z * z), z)
> nose = (cq.Workplane("XZ").moveTo(26.4, 0).lineTo(27, 0)
>         .threePointArc(half(R, 75), (0, 150)).lineTo(0, tip(i))
>         .threePointArc(half(i, tip(i) / 2), (26.4, 0)).close()
>         .revolve(360, (0, 0), (0, 1)))
> print(nose.val().Volume())
> cq.exporters.export(nose, "ogive.step")
> ```
>
> *Expected.* One solid of 10,198.98 mm³.
>
> *Actual.* An open surface body of two faces, and `pcurves failed on 1 of 3
> faces; first: face #122: not supported yet: a face whose boundary does not lie
> on its surface`. The face is the outer one: a `SURFACE_OF_REVOLUTION` of a
> `CIRCLE` whose centre is on the far side of the axis, bounded by the seam, which
> reaches the tip, and the base circle. It depends on the order in which the
> profile was drawn.
>
> *And then.* Start the same profile at the other corner of the base
> (`.moveTo(27, 0)` and no `.lineTo(27, 0)`) and the solid is read, with the right
> volume, but `needs repair before it can be modelled`: `SmSurface::Test #5 Bad
> Surf Pole Approximation: Surface is close to singular at boundary - should be
> tightened to exactly singular`.
>
> *Cause.* `revolution_of` in `solidcore-step/src/topology/swept.rs` takes the
> profile's side of the axis from the middle one of the boundary points,
> `ts[ts.len() / 2]`. That can be the tip, whose distance from the axis is zero, so
> `normalized()` gives nothing and the side falls back to that of the profile's
> farthest point, which for an ogive's circle is the wrong one. In the second
> case the arc is cut where it meets the axis, and its end is some 1e-13 mm away
> from it.
>
> *Suggestion.* Take the side from the boundary point farthest from the axis, and
> put an end of the profile that is a rounding away from the axis on it. With both,
> the two files are read as sound solids.

## A round that would end on another round is refused

*Here:* the kernel's words are passed on with the largest radius that builds. The
app says how much of the face the first round leaves. From 5.1 mm on, where the
kernel builds, the adapter refuses (`blend.rs`): the first round would be gone,
and the top of the wall with it. That is what the radius means and not what
anybody asked for.

Upstream has it: case c of
[#20515](https://github.com/tangency-labs/solidcraft/issues/20515), open. There the
same two rounds build in the other order; here they do not, which is worth a
comment and not an issue of its own.

> **Case c, still so in 0.77.0, 0.78.0 and 0.79.0, and with a wall where neither
> order builds**
>
> *Reproduce.* A wall of 60 x 2 x 20 mm, one long top edge rounded with 1 mm, then
> the other with 1.5 mm:
>
> ```json
> {"commands": [
>   {"command": "solid.box", "params": {"length": 60, "width": 2, "height": 20}},
>   {"command": "solid.fillet", "params": {"edges": [[30, 0, 20]], "radius": 1}},
>   {"command": "solid.fillet", "params": {"edges": [[30, 2, 20]], "radius": 1.5}}]}
> ```
>
> *Expected.* A solid. The rolled cylinder leaves the top face and ends on the
> first fillet, as it ends on the wall behind it when it is larger.
>
> *Actual.* `the fillet is larger than the faces beside its edges allow, at the
> edge at (30.000, 2.000, 20.000): a contact line leaves the face it rolls on; it
> builds at a radius of 0.999 mm`. So it is for every radius we tried over 1 mm up
> to 5 mm. From 5.1 mm on, where the new face passes the first fillet and ends on
> the wall behind it, it builds and the volume is right (2,127.2687 mm³ at 5.1 mm,
> 1,857.0244 at 8.2, both equal to the section worked out by hand).
>
> In the other order, 1.5 mm first and then 1 mm, the second fails too, with other
> words: `the blend failed (status 1001): (...) Fillet Surface Computation
> Failure`.

## A chamfer longer than the round beside it has unequal sides

New in v0.79.0 in this shape. Before, both sides came out far too long.

*Here:* `cad/crates/rw-cad/src/blend.rs`, `cuts_as_asked`. Each side is measured and
a chamfer that is off by more than a hundredth is refused, with the largest
distance found that is right (test `a_chamfer_is_as_long_as_was_asked`).

No issue to file. Upstream means it: past a short arc it takes the arc as carried on,
measures the distance there, and lets the flat of the chamfer run on to the next face
(#45289, and its tests). The longer the chamfer beside the arc, the farther that is from
what was asked, and a distance in a part is one that somebody will measure. To repeat it:

> Extrude by 10 mm the outline (0, 0), (40, 0), an arc of 2 mm radius
> about (38.5858, 1.4142) to (40.5858, 1.4142), (40.5858, 30), (0, 30). Chamfer the
> upright edge at (40, 0), where the line meets the arc at 45°, with an equal
> distance.
>
> Asked for is an end at the distance from the edge on both sides: for 4 mm at
> (36, 0) and, along the arc and the flat after it, at (40.5858, 3.84).
>
> The wall's side is right. The other ends at
>
> | Distance | Ends at, on x = 40.5858 | From the edge, along the faces |
> | --- | --- | --- |
> | 2 mm | 1.98 | 2.14 |
> | 3 mm | 3.82 | 3.97 |
> | 4 mm | 11.07 | 11.23 |
>
> From 5 mm on it is refused, and the refusal names 4 mm as the distance that
> builds.

## Small upright edges rounded after two different rims lose too much

*Here:* nothing. The part is wrong, and nobody is told. It was so in v0.77.0.

Upstream has it as #43664, without a way round it, and v0.79.0 mends the half of it: upright
rounds as large as the larger rim, or larger, come out right now. To repeat the rest: a
block of 40 x 30 x 20 mm, its top edges rounded with 2 mm, then its bottom edges with
4 mm, then its four upright edges with 2 mm. By hand that is 23,365.1718 mm³ and all
three versions give 23,355.4357. With only one of the two rims, or with upright edges of
1 or 1.5 mm where there is one rim, the volume is right to the last digit.

## A second round at the end of a slope takes off too little

*Here:* nothing. The part is wrong, and nobody is told. New in v0.79.0 for the sizes in the
last four rows, which v0.78.0 refused.

Upstream has it as #45269, with a script, and lists it among its known problems. A slope in
the top of a block ends in a slanted face. The slope's edges are rounded first, then the
slanted face's edges on the top and on the back wall.

| Slope | First round | Second round | Taken off, by upstream's reckoning, mm³ | v0.78.0 | v0.79.0 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 8° | 1 mm | 1 mm | 3.9723 | 3.7021 | 3.7021 |
| 15° | 0.5 mm | 0.55 mm | 0.9176 | refused | 0.9015 |
| 18° | 0.5 mm | 0.58 mm | 0.9580 | refused | 0.9453 |
| 20° | 0.5 mm | 0.6 mm | 0.9954 | refused | 0.9847 |
| 21° | 0.5 mm | 0.62 mm | 1.0513 | refused | 1.0427 |

They are single sizes: with 0.05 mm more the second round is right, says upstream.

## Chamfers close together in one feature come out too narrow

*Here:* `blend.rs`, `cuts_as_asked` measures each chamfer and refuses these. It is stricter
than it need be at a pin on a round bar: one foot alone is refused as well from some
0.5 mm on, where the kernel ends 0.589 mm from the edge for 0.6 asked. That is ours to lift.

Upstream has it as #37481 and #45217, and it was so in v0.78.0. To repeat it: a round bar
of 20 mm, 40 mm long, with two pins of 4 mm standing on it 6 mm apart from middle to
middle, and a chamfer at the foot of both.

| Chamfer | One feature for each foot, mm³ | One feature for both |
| --- | ---: | ---: |
| 0.3 mm | 12,831.9206 | 12,831.9206 |
| 0.6 mm | 12,835.7163 | 12,834.0780 |
| 1 mm | 12,845.4372 | 12,840.2100 |

The table is the kernel's own. When it is mended, both columns are the same.

## The face of a chamfer is named after the next edge

*Here:* `Index::mixed_up` and `rims_of` in `names.rs`. After a round or chamfer the
adapter looks which edge's two faces each new face runs beside the farthest. Where that
is not the edge in the kernel's name, and no other face has it, the faces of this feature
are named that way from then on. A pattern rounds the copies anew and carries the
kernel's names on, so those get no name that can be stored.
`names::a_round_is_named_after_its_edge_whatever_its_size` holds it.

Turn a rectangle of 10 x 10 mm, 10 mm from the axis, by 90 degrees and chamfer the four
edges of the end it starts at. `l1` is the line nearest to the axis, then round to `l4`:

| Chamfer | Named after another edge |
| --- | --- |
| 0.2 mm | none |
| 0.4 mm | the face at `l4`, after `l1` |
| 0.6, 1 and 2 mm | the faces at `l2` and `l4`, after `l3` |

A round names the face at `l4` after `l1` at each of these sizes. The edges on the
straight sides are the ones that go wrong, and the name they get is of an edge on a round
side, which they touch at a corner. A reference to such a face is lost when only the size
changes. A script for upstream is still to be tried with their own program.

## Thickening leaves the surface behind

*Here:* the surface is made just before and removed just after, and none of it is
in the part the document describes.

> **Thicken: an option to use up the surface**
>
> *Reproduce.*
>
> ```json
> {"commands": [
>   {"command": "sketch.create", "params": {"plane": "XY", "name": "Line"}},
>   {"command": "sketch.line", "params": {"points": [[0, 0], [40, 0]]}},
>   {"command": "sketch.finish", "params": {}},
>   {"command": "surface.extrude", "params": {"sketch": "Line", "curves": ["l1"], "distance": 10, "body_name": "Sheet"}},
>   {"command": "surface.thicken", "params": {"bodies": "Sheet", "thickness": 2, "body_name": "Wall"}}]}
> ```
>
> *Expected.* A way to say that only the wall is wanted.
>
> *Actual.* The design has two bodies, `Wall` (800 mm³) and the `Sheet` it was
> made from, until a Remove takes the second away.

## What two solids share has no volume when it is thinner than 1e-5 mm

Neither answer is wrong. A frame of a part is kept to a nanometre, so a strip
sits up to 5e-7 mm inside the flat it was put on: the proof sees that, and the
boolean takes the two faces for one. A wire hole under the strip hides it from
the proof, which gives no answer near a curved edge.

*Here:* `cad/crates/rw-cad/src/placed/meet.rs`, `only_a_film`. Where the proof
says that they share something and the boolean gives nothing in either order, one
solid is moved out of the way by less than 2e-5 mm and the proof is asked again.
If nothing is shared then, what was shared was thinner than that everywhere, and
the answer is contact. If not, the pair stays unchecked.

> **`interiors_disjoint`: say how deep an overlap is that the boolean does not see**
>
> *Reproduce.* Two blocks of 40 x 30 x 20 mm, one on the other and 5e-7 mm into
> it. `interiors_disjoint` and `boolean(Intersect)`, which has nothing to give.
>
> *Expected.* A way to tell this from a real overlap that the boolean missed: the
> depth, or a tolerance to pass.
>
> *Actual.* `Some(false)` and `None`. The proof works to 1e-9 of the size of the
> two, the boolean to their tolerance of 2e-5 mm. `penetration_at` cannot settle
> it for a printed carrier and a light strip in contact: with a tolerance of 1e-5
> and two million polls its bracket is 0 to 6 mm.
>
> *And then.* With the strip 1.6e-9 mm off the carrier's flat, over a wire hole,
> the proof took 32 s and was left open; 5e-7 mm off, it took 0.06 s.

## A fillet reads through a null pointer when the link is not optimised

Seen on Linux x86_64 only, in our test program and never in the worker: the
kernel's crates are compiled with `opt-level = 3` and thin LTO, and the program
that contains them is linked with `opt-level = 0`.

*Here:* CI links the kernel's tests as the worker is linked
(`RW_CAD_TEST_OPT=shipped`, see `scripts/cad/test.sh`). On macOS the unoptimised
link works and is the quick default.

*Not ready to file.* The steps below build upstream's own program the way ours was
built when it died. Nobody has run them: they need Linux on x86_64 and a build of
an hour or more. If the program does not die, the fault may be ours, and the draft
goes.

> **Null read in `SurfOfRevolution::rebuild_polar_converter_from` with thin LTO
> and an unoptimised final crate (Linux x86_64)**
>
> *Reproduce.* At v0.77.0, whose release profile is `opt-level = 3`, `lto = "thin"`
> and `codegen-units = 16`:
>
>     cargo rustc --release -p solidcraft-cli -- -C opt-level=0
>     target/release/solidcraft-cli eval plate.json
>
> with this as `plate.json`:
>
> ```json
> {"commands": [
>   {"command": "solid.box", "params": {"length": 60, "width": 40, "height": 5}},
>   {"command": "solid.fillet", "params": {"edges": [[0, 0, 2.5], [60, 0, 2.5], [60, 40, 2.5], [0, 40, 2.5]], "radius": 4}}]}
> ```
>
> *Expected.* What the released program does: one solid of 11,931.33 mm³.
>
> *Actual.* SIGSEGV, `movsd (%rax),%xmm2` with `rax = 0`, in safe code and not at
> the end of the stack. From the top: `rebuild_polar_converter_from`,
> `make_nurb_with_sweep_params_using`, `Cone::reparameterize`,
> `Cone::is_nurb_surface_cone_on`, `implicit::recognise`,
> `AnalyticSupport::on_form`, `face_surface`, `solidcore_convert::brep::build`,
> `blend::exact_round::on_kernel`, `blend::blend_session`.
>
> *Unknown.* Whether the fault is the kernel's or the compiler's.

## Not upstream's

Two limits of ours that look like the kernel's and are not. v0.79.0 does both in
its own program; each is ours to lift. How long a thread may be was the third, and
is now mostly the kernel's.

- **A modelled thread has 60 turns at most** (`MAX_THREAD_TURNS`), for a rebuild has 30 s.
  An edit that makes M6 over 30 mm takes 5 s at a load of 6, over 60 mm 13 s (22 s at a
  load of 20) and over 100 mm 35 s: about nine tenths of it the kernel's, half the sweep
  and half the cut. The kernel's own program does 30 mm in 1.6 s and looks at less of it.
  Ours was the mesher, which went through every point of a face for each point on the
  face's edges; it now looks the nearest up (`cad/crates/rw-cad/src/facet/near.rs`).
- **A helix that runs into its own next turn is refused**, and need not be. The
  kernel gives the union of the turns: a wire of 2 mm on a 20 mm coil with a pitch
  of 1.9 mm, three turns, is 586.9177 mm³, which is the union by hand, and a
  section with the axis inside is refused with the reason.
- **Tapered and several-start threads are refused** for want of a number to hold
  them to. A thread with several starts has the volume of one start of the same
  pitch (`M16xPh3P1.5` and `M16x1.5` over 30 mm both give 5,371.6555 mm³), and
  upstream's `crates/engine/src/thread_tests.rs` holds R 1/2 and 1/2-14 NPT to the
  measures of their standards.
