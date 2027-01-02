# What builds each feature of a part

Every kind a part document has, the operation of the CAD kernel's that makes it,
and the test that builds it. A kind without a row here is not finished. The
operations are variants of `solidcraft_doc::FeatureKind` at the pin in
`third_party/solidcraft/PIN`; the adapter is `cad/crates/rw-cad/src/` (`solids.rs`,
`shaping.rs`, `finishing.rs`, `build.rs` for what makes no solid) and the tests
are `cad/crates/rw-cad/tests/parts/` (`make cad-test`). Each compares a volume, or
a position where there is no volume, with one worked out by hand.

A kind is done when it has: a row in `crates/rw-part/src/document/def/` with its
help, a mapping that writes out every option of the kernel's, limits in
`trust.rs` that a wrong answer breaks, a closed-form test, and a row below.

| Kind | Made by | Test |
| --- | --- | --- |
| `sketch` on a plane, a flat face or a mate frame | `Sketch`, solved by `solidcraft_sketch` | `kinds::a_sketch_is_solved_and_reported`, `sketch::` |
| `extrude`: distance, symmetric, through all, up to a face; new body, add, remove, intersect | `Extrude`, always a plain distance the adapter measures; a pattern makes the one of a cut through all as long as its copies need | `kinds::extrude_every_extent_and_operation`, `repeats::a_copy_of_a_cut_through_everything_goes_through_everything` |
| `revolve`: full and partial | `Revolve` | `kinds::revolve_full_partial_and_symmetric`, `kinds::part_of_a_turn_begins_at_the_sketch_whatever_the_outline`, `names::a_turn_starts_at_its_sketch_whichever_way_it_goes` |
| `sweep` along a path | `Sweep` | `shaping::a_sweep_is_its_section_times_its_path` |
| `loft` | `Loft` | `shaping::lofts_with_a_closed_form` |
| `fillet` of edges and of a face's edges | `Fillet`, `FilletStyle::Constant` | `kinds::fillet_and_chamfer`, `rounds::a_sharp_rim_is_rounded` |
| `chamfer`: one distance, two, distance and angle | `Chamfer` | `kinds::fillet_and_chamfer`, `names::a_round_is_named_after_its_edge_whatever_its_size` |
| `shell` | `Shell` | `shaping::shells_on_every_side` |
| `hole`: plain, counterbore, countersink; through, both ways through, blind, up to a face | `Hole` at the points of a sketch | `kinds::hole_every_mouth_and_extent`, `kinds::a_hole_up_to_a_face_ends_on_that_face`, `kinds::a_hole_from_the_middle_goes_through_both_sides` |
| `linear_pattern`, `circular_pattern`, `mirror` of features and bodies | `Pattern`, `Mirror` | `kinds::patterns_and_mirror_of_features`, `kinds::patterns_and_mirror_of_bodies`, `repeats::` |
| `boolean` between bodies | `Combine` | `kinds::boolean_operations` |
| `boolean` with a component of the rocket or another part | `Import` for each solid, then `Combine` | `typed::components_are_joined_and_cut_as_whole_sets`, `outside::` |
| `plane`, `axis`, `point`, `mate_frame` | the adapter itself (`build.rs`, `place.rs`) | `kinds::planes_axes_points_and_frames` |
| `transform`: move, turn, copy, place another part | `Move` | `shaping::a_body_is_turned_and_then_moved`, `shaping::a_copy_is_a_body_of_its_own` |
| `delete_body` | `Remove` | `shaping::a_part_keeps_at_least_one_body` |
| `split` by a plane | `Split` | `shaping::a_split_leaves_two_bodies_with_names` |
| `draft` | `Draft` | `finishing::drafts_lean_about_the_neutral_plane` |
| `variable_fillet` | `Fillet`, `FilletStyle::Variable` | `finishing::a_variable_fillet_grows_along_its_edge` |
| `thicken`: curves of a sketch, faces of a body | `SurfaceExtrude` or `SurfaceOffset`, `Thicken`, and `Remove` for the surface | `finishing::curves_become_walls`, `finishing::the_faces_of_a_wall_keep_their_names`, `finishing::faces_get_a_layer`; the narrow faces round a layer have no name that lasts |
| `offset_face` | `OffsetFace` | `finishing::faces_move_out_and_in` |
| `thread` | `Thread` with `modeled` | `finishing::a_rod_and_a_hole_are_threaded` |
| `thread` with `style` cosmetic | nothing: the adapter works out size, pitch and length (`finishing.rs`) | `finishing::a_cosmetic_thread_is_told_and_cuts_nothing` |
| `emboss`: text and other outlines, raised or engraved | `Emboss` with a face | `finishing::text_stands_out_of_a_face_or_is_cut_into_it`, `finishing::text_is_wrapped_around_a_rod` |
| `helix` | `Coil` with a sketch | `finishing::a_helix_winds_a_region_around_an_axis` |

The kernel gives a sound solid also where a round or a chamfer is larger than what
it is on, so each one is held against the part as it was (`blend.rs`,
`build/size.rs`, tests in `rounds`):

- A face that does not touch a rounded edge is still there.
- The new face touches one of the two faces beside its edge. With `keep_edges`
  (`overflow`) it also leaves the far edge of each of them where it is.
- A chamfer ends as far from its edge as was asked, to a hundredth, in planes
  square to the edge. With `roll_past` it may end nearer, past the end of its face.

One that fails, by these or by the kernel, is tried again in smaller sizes, and
the hint names the largest that came out, to two figures, and `roll_past` where
that alone would do. That costs the feature
up to a dozen times more and stops after six seconds. A variable fillet says
which of its two sizes is too large, and where.

A cosmetic thread is in no body and in no file of the part, so it travels as words:
`FeatureReport.thread` of the build, `thread` of the feature in `part_get`, and
`threads` of an export's reply. A modelled thread is told in the same places.

What the kernel does not do, or not well enough, and what is done about it is in
[cad-upstream-gaps.md](cad-upstream-gaps.md).
