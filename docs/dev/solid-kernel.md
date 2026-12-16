# Part export: the solid layer and its kernels

`rw export <format> --component <id>` and the app's Fabricate tab write parts
as closed solids. This page records why the code is shaped the way it is and
the traps it guards against. The code's own map is the module doc of
`crates/rw-solid/src/lib.rs`.

Data path: `rw-model` (the evaluated model), `rw-geom` (typed 2D contours in
metres), `rw-solid` (producers, a solid tree in millimetres, the plan, the
mesh backend, B-rep lowering, writers without I/O), then `rw-project`
(`src/export_parts.rs`, the only place that writes a file), then `rw-cli`
and the app.

## Decisions

- **One tree for every part.** Every exportable component compiles to a
  `rw_solid::tree::Node`: revolves, extrudes and lofts of typed contours,
  joined by booleans. Every backend and writer reads that tree. Custom CAD
  later adds a producer of the same tree, so there are no per-kind meshers.
- **The tree stays analytic.** A contour segment keeps its kind: line,
  circular arc, or sampled curve. A sampled curve is dense on-curve points
  plus a deviation bound, never a function, so the tree is plain serde data.
  The mesh backend samples segments at the chord tolerance. The STEP backend
  maps them to exact surfaces.
- **Solids come from profiles, not from `rw-geom` meshes.** The meridian
  profiles and fin planforms go straight into the kernel's revolve and
  extrude. `rw-geom`'s display meshes have seams that do not close exactly
  and cannot express shaped fin sections.
- **Mesh kernel: `manifold-rust`, pinned `=0.19.8`.** It is a pure-Rust port
  of the C++ Manifold kernel 3.5.4 (Apache-2.0) with no `unsafe`, and it
  builds for `wasm32-unknown-unknown`. A spike compared it with the C++
  kernel on RocketWright shapes: status agreed in 488 of 488 cases, 451 of
  454 outputs were bit-identical, the largest relative volume difference was
  5.9e-11, and native and wasm32 outputs agreed bit for bit in 488 of 488.
  C++ Manifold over FFI was rejected: it needs cmake and a C++ compiler on
  every build and its wasm32 support is provisional. It stays the fallback
  if the port regresses.
- **Adopt with guards.** The port has one maintainer, was mostly written by
  coding agents, and has hard `assert!` sites in its boolean path. The
  guards below are requirements, not style.
- **Not in `rw-wasm`.** Export runs in the sidecar. Linking the kernel into
  `rw-wasm` adds about 0.7 MB raw and would break the 2.17 MB gate in
  `scripts/build-wasm.sh`. The viewport keeps `manifold-3d` for its cut
  previews. `rw-solid` still builds for wasm32 and must give the same bytes
  there, so a later change can move the viewport onto it.
- **STEP carries exact surfaces.** A tube is two cylinders and two planes,
  not a few hundred triangles. A mesh written as STEP is a failure, because
  CAD cannot dimension or edit it.
- **STEP backend: OpenCascade 8.0.x, linked statically, behind our own C
  ABI.** `crates/rw-occt-sys` compiles `cpp/rwocc.cpp` and exposes six calls
  (build, check, measure, write STEP, read STEP, free) that name nothing
  kernel-specific. The kernel decides nothing about geometry: `rw_solid::brep`
  lowers the tree to a flat program in pure Rust, choosing every surface,
  each face's direction and each spline fit. No pure-Rust B-rep kernel
  passed the same cases. The C ABI is also how another kernel is tried
  later (see Trying another STEP kernel).
- **Both shipped binaries carry STEP.** The packaged app's sidecar and the
  CLI kit build with `--features step`, and `make package` and `make kit`
  fail without it. A developer build without the feature builds and tests
  everything else, and answers a STEP request with a stable error ("this
  build cannot write STEP"). `ExportOut.writable_formats` is how the app and
  the CLI learn that.

## Guards on the mesh kernel

`crates/rw-solid/src/mesh/kernel.rs` is the only file that names the kernel.
It owns each pitfall so no caller can forget one:

- It checks the kernel's status on every operand and every result. The
  kernel answers a boolean whose operand failed to import with success and
  drops that operand.
- It turns every contour counter-clockwise (holes clockwise) and refuses a
  primitive whose signed volume is not positive. The kernel drops a
  clockwise contour, or revolves it inside out, with a success status.
- It passes the exact boolean engine and an explicit segment count on every
  call. The kernel's defaults are process-global.
- It hands raw polygons to extrude and revolve. The kernel's cross-section
  type snaps vertices to a 1e-8 grid, which would move stated dimensions.
- It takes f64 positions in and out.

Around the adapter:

- **Layering.** Only `rw-solid` may name `manifold-rust`, with its `parallel`
  feature off. `cargo xtask audit` fails on another manifest naming it, on
  `rayon` in a pure crate, and on `rw-api` or `rw-wasm` reaching `rw-solid`.
  `crates/rw-solid/tests/source_scan.rs` checks the source side.
- **Panics.** `export_parts.rs` runs each solid under `catch_unwind` and
  turns a kernel panic into an export error naming the component. This only
  works because the native release profile unwinds; only the `wasm` profile
  aborts. `cargo xtask audit` (check `panic`) refuses `panic = "abort"` on
  any profile that can build the sidecar.
- **Output check.** `mesh/check.rs` checks every solid on the positions as
  written: each directed edge once and its reverse once, no triangle with a
  repeated index or zero area, positive signed volume. STL is rounded to f32
  first, coincident vertices merged and degenerate triangles dropped, then
  checked. A solid that fails is an error, never a file.
- **Determinism.** The same model and options give the same bytes on macOS
  arm64, Linux x86_64 and wasm32. Transcendental math goes through
  `rw_geom::det` (the pure-Rust `libm`). Lengths enter a tree rounded to
  1e-6 mm and angles to 1e-12 rad. `make solid-wasm-test` evaluates the
  trees in `crates/rw-solid/tests/trees/` both ways and compares bytes.
  `crates/rw-cli/tests/golden/export/sha256.txt` pins exported files; change
  it only with a stated reason (`RW_BLESS=1`).
- **Speed.** The dev and test profiles build `rw-solid`, the kernel and its
  arithmetic crates at `opt-level = 3` (root `Cargo.toml`). Unoptimised, the
  kernel is too slow for `make dev` and the tests.

## Guards on the STEP kernel

`crates/rw-project/src/step_dispatch.rs` runs every STEP file through the
same order, and any step can fail with an error naming the component:

1. Lower the placed tree to a B-rep program at the export's tolerance.
   A sampled curve becomes a spline through some of its samples, refined
   until it holds the tolerance between and beyond them (the lowering
   module's doc gives the rule); where refining reaches its stated ceiling
   the export is refused in plain words, never as an internal error.
2. Build it.
3. Check it: valid, closed, no edge on more than two faces, and the solid
   and shell counts of the settled plan (`ExportPlan::settle`): the parts
   of the same tree's mesh and the closed shells of each
   (`PlannedSolid::shells_per_solid`), counted independently, so a merge
   whose parts do not touch, a part a cut splits and a cavity a cut seals
   are all expected. Each solid's shells are compared, both lists sorted,
   not only the total.
4. Measure the volume and compare it with the mesh of the same tree. Past
   the tolerance it warns (`RW-W305`). Past 1% it is an error: a fuse that
   lost most of a solid still passes every count check.
5. Write it with a fixed header: the file name, the epoch as time stamp, no
   author or organisation, so two runs give the same bytes.
6. Read the bytes back with none of the reader's repairs that change
   geometry or topology, so the check sees the file as written, and compare
   counts, faces per surface type, and volume to 1e-6. Reading rebuilds the curves, which
   moves a sound solid by up to 2.3e-8 in the sweep.

Identical solids of one export (the instances of a fin set, one file each)
are built, checked and read back once; the others are only written again
under their own names. The kernel's solid is held only for the length of
that export and on its thread. Between calls the session keeps the last
export's bytes, so a dry run followed by the write of the same plan builds
once.

Also:

- One process-wide lock wraps every kernel call (`rw-occt-sys/src/shim.rs`).
  The kernel keeps process-wide counters, so the CI check runs the cases in
  two processes and requires byte-identical files.
- The kernel must print nothing. A subprocess test (`tests/quiet.rs`) and the
  linked probe in `scripts/step/check.sh` fail on any output.
- Lofts skip the kernel's compatibility pass. The lowering already matches
  the sections segment by segment, and that pass can join a segment to the
  wrong one: a twisted solid, valid and closed but short of its volume.
  Instead the shim checks that each lateral face joins the two edges it was
  asked to, and refuses the loft otherwise.
- `crates/rw-occt-sys/tests/sweep.rs` exports every exportable part of the
  fixtures, a spread of fins, noses and transitions, and the shapes the
  outside review found wrong, each settled as the product settles it, and
  compares each STEP volume with its mesh.

## Merges

`--merge` (R2.3) joins what the model mounts, in `crates/rw-solid/src/fuse.rs`:

- **Extensions.** Fins, lugs and buttons are extended into their parent by
  the fuse depth, along its surface on a tapered or curved parent. An inner
  part whose outer surface fits a bore (a coupler, ring or bulkhead in a
  tube, a mount in its rings) gets a band that reaches the fuse depth into
  both; the band keeps both parts' cuts and tab slots. The fuse depth is
  at most 1 mm and at most half the wall of the section the child sits on
  (a shoulder has its own wall), measured towards the axis, so no merge
  puts material in a bore.
- **Tab to mount, tab to ring.** A tab that goes through the wall stands on
  the motor mount along a line, which no kernel fuses: a block the fin's
  thickness wide reaches from under the tab into the mount by its fuse
  depth. A tab that ends on a centering ring's face gets a block across
  that end, inside both, because rounding can put the two faces a hair
  apart or together. Fin cans (`--children --merge` on a fin section) are
  one solid in every format because of these blocks.
- **Constructions.** A merge is not one tree but a fixed, ordered list of
  up to twelve (`CONSTRUCTIONS`, `Merged::constructions`), all inside R2.3:
  extensions that follow the parent or plain ones, a flush fin end squared
  off or left as the fin's section, the whole fuse depth or half of it, a
  shaped or canted fin carried down through its own section or standing on
  a plain block under its root, and a fin end flush with its parent's
  relieved by a hair so the two end faces never share a plane. The first
  is the full fuse depth following the parent, the solid most merges
  write and the export goldens pin. The mesh formats use the first construction that
  passes the mesh, merge, STL and 3MF checks (`fuse::mesh_choice`, at plan
  time; the plan keeps that evaluation and the export reuses it). STEP
  tries them in the same order and uses the first that passes every check
  above, and one that is not the mesh's must agree with the mesh's volume
  within R3.4's bound (`step_dispatch::step_part`). Nothing but the trees
  decides, never time or threads.
- **Refusals.** Parts that only touch with no rule above (a nose shoulder
  inside the next tube), or touch only along a line or at a point, are an
  error ("these parts share no volume"), since the welded mesh would fail
  the output check. A nose whose shoulder only touches its shell is two
  pieces of one component; merging it is refused naming the nose, with the
  hint to export it without merge, one part per piece.
- **Known STEP refusals.** A shaped or canted fin on a curved parent at or
  near its end (ogive and power noses, ogive transitions, boattails), and
  canted rounded elliptical fins on a tube, can fail every construction in
  the exact kernel while STL and 3MF write. The export then refuses with the
  mesh construction's kernel error and writes nothing. The cases are listed
  in `STEP_REFUSALS` in `crates/rw-occt-sys/tests/sweep.rs`; the merge
  matrix there (`RW_MERGE_MATRIX=full`, about 1,900 merges and hours; a
  spread of about 85 otherwise) fails when a case outside the list is
  refused, and a listed case that writes is not a failure.

## Shapes the model leaves open

The model defines mass and aerodynamics; it does not say what every shape
looks like as a solid. These rules fill the gaps.

- **Separate bodies.** A component whose solid is not one connected body
  (a nose whose shoulder does not touch its shell, or meets it with no
  material between them) is written one solid per body, `<id>-part<n>`, fore
  to aft, with the loose-parts warning naming each joint's station, read
  from the section the producer revolved. Nothing is moved or invented. A
  part that a cut splits stays one file holding the pieces, with the same
  warning.
- **Cutters.** A cut child is subtracted as the viewport subtracts it
  (`app/apps/web/src/viewport/cuts.ts`), so material inside a cutter's bore
  stays. A cut attached to a centering ring, bulkhead or engine block cuts
  that part. A cut attached to a cut is refused, naming both cuts: mass
  takes its volume off the rocket while the viewport leaves it out, so
  neither subtracting it from the cutter nor ignoring it is the model's
  solid. The fix is to attach the inner cut to the part itself.
- **Tab slots.** The slot cutter is the tab's placed box, from the fin's
  root radius minus the tab height and clearance to 1 mm past the parent's
  largest radius over the tab. A zero-height tab makes no tab and no slot.
- **Notched or stepped freeform fins with a shaped section.** The envelope
  loft intersected with the planform extrude.
- **`rounded` where the local chord is below the thickness.** An ellipse of
  chord by thickness, with sampled edge caps at every station so the
  sections' segment lists match.
- **Shaped root with a flat tab.** The loft gains a copy of its root section
  `min(tab height / 2, 0.5 mm)` below the root line, kept only inside the tab
  prism, so the two overlap and nothing is added outside the tab.
- **Fin volume references.** `section_plate_volume` leaves the tab out, so
  every fin reference adds the tab slab. An elliptical fin is compared with
  the model's 64-gon value within the volume bound; past it, with
  `section_plate_volume` on the planform sampled at the export's count.
- **Secant ogives.** An arc whose sagitta is under a tenth of the tolerance
  is a line.
- **Short ogives.** A tangent or secant ogive shorter than its radius
  change ends where the model's radius function ends, below the stated
  base radius: the arc from the tip to that radius, as the model draws it.
- **Hemispheres.** An ellipsoid as long as its radius change is a quarter
  circle, so its wall and its cavity are arcs and STEP gets a sphere or a
  torus, not a spline.
- **Typed cavities.** A shelled nose's or transition's cavity takes one of
  two forms, chosen once per part by
  `rw_solid::produce::shell::cavity_form`: the analytic offset of each typed
  segment carried on to the end planes (one cone for a conical wall), or the
  model's own cavity, which holds its radius from where the offset stops
  short of an end plane. The plain offset is the shape a designer draws, so
  it is used whenever its volume is within the volume bound of the model's
  at the finest tolerance an export may ask (0.001 mm), and so at every
  one; the kit boattail's differs by a sliver, 0.755 mm of bore at its aft
  plane, about 15.6 mm^3. A steep or thick wall whose offset runs far past
  an end plane, an offset that would weld on a shoulder the model holds
  apart, or a blunt end whose offset crosses itself at any tolerance takes
  the model's form. A mesh would fill a crossing section by its winding
  and a face cannot be made of it, so a part whose chosen section still
  crosses itself (the model's own cavity folds over a bend tighter than the
  wall) is refused by name in every format. Deciding at the default tolerance would let a blunt transition pass
  with the offset there and then be refused at a finer one. The choice
  ignores the requested tolerance, so a part has one shape in every export
  and format; the volume check at the export's own tolerance then still
  refuses, by name, a part that cannot hold the bound.

## Trying another STEP kernel

`make step-kernel-cases` runs the ten reference solids of
`crates/rw-occt-sys/tests/cases.rs` alone, in release, on OpenCascade. To try
another B-rep kernel (a pure-Rust one, say), build it as a static library
`lib<name>.a` that exports every function of
`crates/rw-occt-sys/include/rwocc.h` (the six calls and the four support
calls) with the same struct layouts and rules, then run:

```
make step-kernel-cases RW_STEP_KERNEL_CANDIDATE=/abs/path/lib<name>.a
```

The crate's build script then links that library in place of the shim and
OpenCascade, and warns that it did; the cases and the safe wrapper are
unchanged. Only the test that the pinned OpenCascade is linked is skipped.
A Rust kernel is a `staticlib` crate of `#[unsafe(no_mangle)] extern "C"`
functions. The library must be self-contained, since nothing else is linked
with it. The variable is a developer setting that no shipped build sets.
Turning it on or off rebuilds `rw-occt-sys` and nothing else.

## OpenCascade: the pin, the build, the licence

`third_party/occt/PIN` holds `tag`, `commit`, `sha256`, `url` and `git`. The
commit is the durable pin. GitHub does not promise the bytes of a generated
archive, so when the tarball's sha256 differs, `scripts/build-occt.sh`
fetches the commit with git and checks its id.

- `make occt` builds the pristine source into `third_party/occt/install/`,
  one prefix per link kind (`static`, `shared`). It needs a C++17 compiler
  and cmake 3.10 or later; the static install alone takes about 20 to 25
  minutes. Once the tarball is fetched the build is offline. Nothing of
  OpenCascade is committed or patched. Setup details: `environment.md`,
  OpenCascade.
- All 26 toolkits that the modelling and STEP modules pull in are built;
  only the 15 in `TOOLKITS` (`crates/rw-occt-sys/build.rs`) are linked.
  Exceptions stay on (`BUILD_RELEASE_DISABLE_EXCEPTIONS=OFF`), so the shim
  can turn `Standard_Failure` into typed errors.
- Size: the stripped CLI may grow by at most 20 MB with the backend
  (`scripts/step/binary.sh`, in the CI `step` job). The static build uses
  `-Os` and hidden visibility to stay well under it. Measure before adding a
  toolkit.
- `RW_OCCT_ROOT` (default `third_party/occt/install`) and `RW_OCCT_LINK`
  (`static`, the default, or `shared`) are the only settings. Nothing in the
  shim, the Rust code or the tests differs between the two.
- Cargo applies `rustc-link-arg` only to the emitting package's own targets.
  So every package that links a binary or test with the shim (`rw-occt-sys`,
  `rw-project`, `rw-cli`) emits the link arguments itself: static
  `libstdc++` and `libgcc` on Linux, and the run path in shared mode. macOS
  links the system `libc++`. A binary must load only system libraries.
- Shared mode puts the OpenCascade libraries beside the binary, found by
  `@loader_path` or `$ORIGIN`. `scripts/step/stage-shared.sh` copies the
  ones a binary loads next to it and drops the build's absolute run path;
  `make kit` and `make package` call it when `RW_OCCT_LINK=shared`. `make
  check-step-shared` runs the STEP tests from a relocated copy and requires
  the ten reference solids and the seven B5 exports to match the static
  build byte for byte. CI runs it only by hand (the `step-shared` job of
  `ci.yml`, on workflow_dispatch), so run it after touching the build
  scripts or the OpenCascade build.
- Licence: LGPL-2.1 with the Open CASCADE exception. It is linked as a
  library and never vendored, and its source is never read to write
  RocketWright code. Both licence texts are in `LICENSES/` and ship with the
  app and the kit. Static linking is fine while RocketWright's source is
  public, since a user can relink (`NOTICE.md` gives the recipe;
  `RW_OCCT_SOURCE` builds a modified tree with the release's options). Each
  release publishes the pinned OpenCascade source beside its binaries
  (`opencascade-<tag>-source.tar.gz`, from `scripts/build-occt.sh source`),
  since a link to upstream's server is not access "from the same place". If
  RocketWright's source ever stops being public, ship shared mode instead.

To move the pin: change `tag`, `commit` and `sha256` together, run
`make occt` (the stamp holds the pin, so it rebuilds), then `make
check-step` and `scripts/step/binary.sh`. Update the `NOTICE.md` row and,
if they changed, the texts in `LICENSES/`. CI caches the install by the
PIN, and a tag run sees only caches saved on `main`, so the first release
after a pin change builds OpenCascade from source.

## Bumping `manifold-rust`

1. Change the exact pin in `crates/rw-solid/Cargo.toml` and keep `parallel`
   off. Add `NOTICE.md` rows for any new dependency, then run `cargo xtask
   audit`.
2. Read the changelog against each guard above: status reporting, contour
   orientation, process-global defaults, cross-section snapping.
3. Run `cargo test -p rw-solid`, `make solid-wasm-test`, `cargo test -p
   rw-cli --test export_golden`, and `make check-step` (its sweep compares
   every STEP volume with the new mesh).
4. Move `PIN_VERSION` and `PIN_INTEGRITY` in `scripts/kernel-diff/run.sh` to
   the C++ release the new port follows (npm's `dist.integrity` for
   `manifold-3d`), then run `make kernel-diff` (below).
5. A golden hash or B-rep snapshot that moves needs a reason. Re-bless with
   `RW_BLESS=1` only when the new bytes are right, and say why in the
   commit.

### The differential check

`make kernel-diff` repeats the adoption spike's comparison of the port with
the kernel it ports, which no gate does. It is opt-in and needs Node, and
the network on its first run.

- `crates/rw-solid/examples/kernel_diff.rs` evaluates each tree of
  `crates/rw-solid/tests/trees/` as export does. It then replaces every leaf
  (revolve, extrude, loft) with the mesh rw-solid builds for it in place,
  rounded to f32 because upstream's JavaScript build takes f32 positions.
- `scripts/kernel-diff/run.sh` fetches `manifold-3d` (the C++ kernel built
  for WebAssembly, Apache-2.0) into `target/kernel-diff/` at a pinned version
  and integrity. It is never a dependency of the workspace or the app, and
  nothing ships it.
- `scripts/kernel-diff/compare.mjs` runs the same booleans on the same
  triangles upstream, each a left fold with every step forced as the adapter
  does, and prints a table. It fails when volume or area differ by more than
  1e-9 relative, a bounding-box coordinate by more than 1e-9 mm, or the
  shell count at all. Upstream counts connected shells, not rw-solid's
  `parts`, so shells are what is compared.
- It also requires rw-solid's result on the f64 leaf meshes to match the
  committed tree's to 1e-9, so a difference is the kernel's, not the
  harness's.

The spike's largest difference was 5.9e-11 relative; the committed trees
agree to about 1e-15. A difference is a reason to read the port's changelog
and the failing tree before taking the bump.
