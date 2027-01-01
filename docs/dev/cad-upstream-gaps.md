# Where the CAD kernel falls short

Each entry says what is missing or wrong in SolidCraft v0.79.0, how RocketWright
gets by, and an issue for upstream, drafted. None of them is filed: that is the
owner's to do. Look at each again when the pin moves, and take out the ones that
are closed. The drafts name the features as SolidCraft's document does.

| Gap | What a user meets |
| --- | --- |
| [A pointed nose is not read](#a-pointed-nose-in-a-step-file-is-not-read) | nothing: patched here |
| [A second round that ends on the first](#a-round-that-would-end-on-another-round-is-refused) | a refusal with a smaller radius that works |
| [A chamfer longer than the round beside it](#a-chamfer-longer-than-the-round-beside-it-has-unequal-sides) | a chamfer that is too long on one side |
| [A long modelled thread](#a-long-modelled-thread-takes-too-long) | at most 30 turns, or a cosmetic thread |
| [A coil that runs into itself](#a-coil-that-runs-into-itself-is-made) | a refusal before the kernel is asked |
| [Thickening leaves the surface](#thickening-leaves-the-surface-behind) | nothing |
| [Threads with a taper or several starts](#threads-with-a-taper-or-several-starts) | a refusal |
| [A film too thin for the boolean](#what-two-solids-share-has-no-volume-when-it-is-thinner-than-1e-5-mm) | nothing: it is contact |
| [A null read in an unoptimised program](#a-fillet-reads-through-a-null-pointer-when-the-link-is-not-optimised) | nothing: the worker is optimised |

## A pointed nose in a STEP file is not read

*Here:* `third_party/solidcraft/patches/0003-step-read-pointed-nose.patch` mends
the reader, in the two places the draft names. The test
`a_pointed_nose_from_another_program_is_read` reads two noses OpenCascade wrote.

> **STEP: a face of revolution that reaches its axis is refused**
>
> *Reproduce.* Revolve the arc of a tangent ogive (27 mm radius at the base,
> 150 mm long, radius of the arc 430.1667 mm) about its axis with OpenCascade
> 8.0, close it with a disc, write STEP and import it. The outer face is a
> `SURFACE_OF_REVOLUTION` of a `CIRCLE` whose centre is on the far side of the
> axis, bounded by the seam (an arc that starts at the tip) and the base circle.
>
> *Expected.* One solid of 184,904.70 mm³.
>
> *Actual.* `a face whose boundary does not lie on its surface`. It depends on
> the order of the edges: the same face is read when the seam comes first.
>
> *Cause.* `revolution_of` in `solidcore-step/src/topology/swept.rs` takes the
> profile's side of the axis from the middle one of the boundary points,
> `ts[ts.len() / 2]`. With the base circle first and the seam second that is the
> seam's first point, the tip, whose distance from the axis is zero, so
> `normalized()` gives nothing and the side falls back to that of the profile's
> farthest point, which for an ogive's circle is the wrong one.
>
> *Suggestion.* Take the side from the boundary point farthest from the axis.
>
> *And then.* With that mended, a hollow ogive nose (180 mm long, 98 mm wide, wall
> 2.5 mm, with a shoulder) is read with the right volume but fails the kernel's
> check: `SmSurface::Test #5 Bad Surf Pole Approximation: Surface is close to
> singular at boundary - should be tightened to exactly singular`. The arc is cut
> where it meets the axis, and its end is some 1e-13 mm away from it. Put on the
> axis, it passes.

## A round that would end on another round is refused

*Here:* the kernel's words and its largest smaller radius are passed on. The app
says how much of the face the first round leaves.

> **Fillet: refused where the rolled face ends on a neighbouring fillet, though a
> larger radius builds**
>
> *Reproduce.* Extrude a rectangle of 60 x 2 mm by 20 mm. Fillet one long top edge
> with 1 mm. Fillet the other long top edge with 1.5 mm.
>
> *Expected.* A solid. The rolled cylinder leaves the top face and ends on the
> first fillet, as it does on the wall's far side when it is larger.
>
> *Actual.* `the fillet is larger than the faces beside its edges allow: a contact
> line leaves the face it rolls on; it builds at a radius of 0.999 mm`. So it is
> for every radius over 1 mm up to 5 mm, whatever `overflow` says. From 5.1 mm on,
> where the new face passes the first fillet and ends on the wall behind it, it
> builds and the volume is right (2,127.2687 mm³ at 5.1 mm, 1,857.0244 at 8.2,
> both equal to the section worked out by hand).

## A chamfer longer than the round beside it has unequal sides

New in v0.79.0 in this shape. Before, both sides came out far too long.

*Here:* nothing. The wall's side has the size that was asked for. What a user meets
is a chamfer that runs too far up the other side, without a word.

> **Chamfer: past a short arc the second side is longer than the distance**
>
> *Reproduce.* Extrude by 10 mm the outline (0, 0), (40, 0), an arc of 2 mm radius
> about (38.5858, 1.4142) to (40.5858, 1.4142), (40.5858, 30), (0, 30). Chamfer the
> upright edge at (40, 0), where the line meets the arc at 45°, with an equal
> distance.
>
> *Expected.* The cut ends at the distance from the edge on both sides: for 4 mm at
> (36, 0) and, along the arc and the flat after it, at (40.5858, 3.84). Or a refusal.
>
> *Actual.* The wall's side is right. The other ends at
>
> | Distance | Ends at, on x = 40.5858 | From the edge, along the faces |
> | --- | --- | --- |
> | 2 mm | 1.98 | 2.14 |
> | 3 mm | 3.82 | 3.97 |
> | 4 mm | 11.07 | 11.23 |
>
> From 5 mm on it is refused, and the refusal names 4 mm as the distance that
> builds.

## A long modelled thread takes too long

M6 on a machine with ten cores and five times the work it has cores for: 10 turns
5 to 6 s, 20 turns 9 to 14 s, 30 turns 23 to 29 s, 40 turns 41 s. A rebuild has
30 s.

*Here:* a thread of more than 30 turns is refused before the kernel is asked, and
says to thread a shorter length, or to make it cosmetic, which cuts nothing and
keeps the size, pitch and length with the part.

> **Thread: the time grows faster than the length**
>
> *Reproduce.* A rod of 6 mm diameter and 40 mm length; `Thread` M6, `modeled`,
> over all of it.
>
> *Expected.* Time in proportion to the turns, a few seconds here: every turn but
> the first and the last is the same.
>
> *Actual.* 41 s for 40 turns, 23 to 29 s for 30, 5 to 6 s for 10, on ten busy
> cores. The kernel's own tests allow a quarter of an hour for M8 x 60.
>
> *Suggestion.* Cut the groove of one turn and repeat it along the thread.

## A coil that runs into itself is made

*Here:* the adapter looks at the outline first: it must stay on one side of the
axis, and must not cross itself moved by one pitch.

> **Coil: a section taller than the pitch gives a solid that covers itself**
>
> *Reproduce.* A rectangle of 2 x 3 mm (3 along the axis), its middle 10 mm from
> the axis. `Coil` with pitch 2 mm, 3 turns. Or any section that the axis goes
> through.
>
> *Expected.* A refusal, or the union of the turns.
>
> *Actual.* A solid that passes the body check. Its volume is that of the section
> times its path, 1,131 mm³, so what two turns share is counted twice, and nothing
> later tells.
>
> *Suggestion.* Refuse a section that meets itself moved by the pitch, or that
> has the axis inside.

## Thickening leaves the surface behind

*Here:* the surface is made just before and removed just after, and none of it is
in the part the document describes.

> **Thicken: an option to use up the surface**
>
> *Reproduce.* `SurfaceExtrude` a line, then `Thicken` the surface body by 2 mm as
> a new body.
>
> *Expected.* A way to say that only the wall is wanted.
>
> *Actual.* The part has two bodies, the wall and the surface it was made from,
> until a `Remove` takes the second away.

## Threads with a taper or several starts

They build, but no closed form checks them here, and nothing in a rocket has
asked for one.

*Here:* refused as unsupported, with the size that was asked for.

> **Thread: state what a tapered and a multi-start thread should measure**
>
> *Reproduce.* `Thread` with `1/8-27 NPT`, and with `M16xPh3P1.5`, on a rod of the
> right diameter.
>
> *Expected.* The volume or the pitch diameter such a thread should have, in the
> documentation or in a test, so that a program built on the kernel can check it.
>
> *Actual.* Both build, and we found nothing to hold the result against.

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

Seen on Linux x86_64 only, in the test program and never in the worker: the
kernel's crates are compiled with `opt-level = 3` and thin LTO, and the program
that contains them is linked with `opt-level = 0`.

*Here:* CI links the kernel's tests as the worker is linked
(`RW_CAD_TEST_OPT=shipped`, see `scripts/cad/test.sh`). On macOS the unoptimised
link works and is the quick default.

> **Null read in `SurfOfRevolution::rebuild_polar_converter_from` with thin LTO
> and an unoptimised final crate (Linux x86_64)**
>
> *Reproduce.* Build a program on `solidcraft-doc` for `x86_64-unknown-linux-gnu`
> with `lto = "thin"`, `codegen-units = 16`, `opt-level = 3`, its own crate with
> `-C opt-level=0` (`cargo rustc --release -- -C opt-level=0`). In it, round
> the upright edges of an extruded plate. Ours died in the first fillet it made.
>
> *Expected.* What the same program does with `opt-level = 3`, and on macOS arm64
> with either: the part.
>
> *Actual.* SIGSEGV, `movsd (%rax),%xmm2` with `rax = 0`, in safe code and not at
> the end of the stack. From the top: `rebuild_polar_converter_from`,
> `make_nurb_with_sweep_params_using`, `Cone::reparameterize`,
> `Cone::is_nurb_surface_cone_on`, `implicit::recognise`,
> `AnalyticSupport::on_form`, `face_surface`, `solidcore_convert::brep::build`,
> `blend::exact_round::on_kernel`, `blend::blend_session`.
>
> *Unknown.* Whether the fault is the kernel's or the compiler's. No smaller
> program shows it yet.
