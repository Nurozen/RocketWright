# Project session, lock, forwarding, history, watcher (M1.25b-M1.29)

`rw_project::Session` is the only writer of project files (I1) and runs every
`rw_api::Command` (I2). Code: `crates/rw-project/src/{layout,library,session,journal,lock,history,watch,check}.rs`,
`crates/rw-project/src/session/parts/`, `crates/rw-cli/src/forward.rs`.

## Layout (`layout.rs`, `library.rs`)

- Sources: `rocketwright.toml`, `*.rw.toml`/`*.rw.json` outside `lib/`, `runs/`,
  `renders/`, `artifacts/`, and hidden directories (depth <= 4). `parts/*.rw.toml`
  merge by `include`. `parts/<id>.part.toml` (a custom part, [part-documents.md](part-documents.md))
  and `parts/parts.lock.toml` are sources too, and so is `lib/bodies/<id>.step`, the STEP
  file of a solid that parts are made with. `artifacts/` is where agents keep planning and scratch files.
- `rw_model::source::source_kind` is the one rule for what a path holds: a
  document of the rocket, a part document, the part lock, or a body. Discovery, export
  protection, `project_validate`, `rw fmt`, the store and the WASM source filter
  all ask it. A new kind of source file is a new variant there.
- Library: `lib/components/*.rw.toml`, `lib/materials/*.rw.toml`, `lib/motors/*.eng|*.rse`,
  `lib/fonts/*.ttf|*.otf`.
  `rocketwright.toml [lib.sha256]` pins each file:
  - mismatch, or a recorded file missing: `RW-E006 lib-hash` (error; the file is not used);
  - file with no recorded hash: `RW-W003 lib-unrecorded` (warning; used).
- `lib/bodies/` is under `lib/` and is no library: a part refers to a body by its
  contents, so as a source it is watched, undone, copied before an agent's turn and
  counted in `project_revision`, and `[lib.sha256]` does not pin it. The lock has the
  digest instead (`uses` of a part). A file whose name is no id is reported like a
  badly named part. `Session::files` and the `inputs` of a report leave bodies out:
  what reads those takes documents of a few kilobytes.
- Library materials merge into evaluation as defaults (project definitions win).
  Component presets and motors are search-only (`library_search`, `library_show`).
  A font is what a text of a custom part may name ([part-documents.md](part-documents.md)).
- `Session::lib_record` writes the current hashes into `[lib.sha256]` (a normal step).

## Project lifecycle in the app

- `project.create` (`app/apps/server/src/project/create.ts`) spawns `rw init`,
  or `rw import ork` for an `.ork` from Welcome, into `<location>/<name>` and
  then opens the result. It is the only write outside a session, and the CLI
  takes the project lock itself. It refuses before spawning if the target
  already holds a project.
- `project_rename` writes the name to `rocketwright.toml` and `rocket.rw.toml`
  in one step. The folder and every id stay. The name is in the model hash, so
  a rename outdates every run; the UI warns first.
- Removing a component also removes its `motors` and `deploy` entries, and those
  of everything removed with it, from every configuration, in the same step
  (`config_entry_removals`), so an undo restores them together. References that
  can stay broken on purpose keep their diagnostics: `/stage/<id>/first`, feed
  `node.component`, expressions, and `[report]`.
- `run_delete` removes one stored run and records no history step: the run
  store is not part of the model, so nothing else changes byte for byte. It
  refuses while that sim has a job running.

## Mutation pipeline (`session.rs`)

ops -> `TomlStore::preview` -> eval (+library, +part lock) -> the rows of custom parts (below) -> `Checker` -> dry run returns
-> atomic write (temp + rename; several files: the journal, below) -> own-write set -> history step -> events ->
`MutationOut { step: "step:<n>", model_hash, delta, warnings }`.

- The checker is a seam (`Checker`). The default `StaticChecker` builds
  geometry, motors, mass, and aero from the evaluated model and runs
  `rw_check::check_static`; deltas are `CheckDelta::between`, and step
  metrics carry the liftoff mass and margin. Motor refs resolve through the
  library (`generic:<id>`, `lib:<path>[#<designation>]`, or a designation;
  hash-mismatched files are not used). `StaticCheckDouble` (diagnostics and
  dimensions, zero physics) remains for write-path tests.
- A no-op mutation writes nothing and records no step (D3). A `history_restore` of
  another version records one even when no file changes (`Session::goes_back`):
  two steps may differ only in what the engine works out again, the headers and
  rows of the part lock, and the app's undo finds its place from the steps alone.
- Opening a writer session records `Project opened` (first time;
  `Project created` when RocketWright wrote the files itself) or `External edit`
  (files changed while no owner ran); an unchanged tree adds nothing.

## Commits of several files (`journal.rs`)

A commit that writes or removes more than one file, a part document or the part
lock, a restore, or a file its caller marks (`CommitOptions { journal: true, .. }` to
`Session::commit_with`), happens whole or not at all. A commit of one other
file is a single rename and does not use any of this. Order:

1. Each new text is staged: a synced hidden file beside its target
   (`.<name>.rw-tmp-stage-<pid>-<n>`).
2. `.rw/journal.json` is written atomically. This is the commit point. It
   names each staged file, its target and the hash the target is expected to
   hold (or that it is absent), each file to remove with its hash, the head
   step, and the step's whole record (title, origin, thread, tool, kind,
   model hash, metrics, time).
3. Targets are replaced, then removals done. A target gets its own temp file
   and rename; the staged file is not the one renamed, because an editor
   could then change the only copy of the committed text.
4. The history step is recorded and synced (gix does not sync objects or refs).
5. The journal is removed, then the staged files.

- `Session::open` (writer) finishes a journal it finds before it reads the
  project, so no half commit shows up as `External edit`. The step is the one
  the commit would have recorded, its time included. When the head is no
  longer the journal's, the step is already recorded and only step 5 is left:
  nothing else may record a step while a journal is on disk.
- A journal that does not parse, that names a path outside the project or a
  staged file that is not one, or whose staged files are gone, is a commit
  that did not happen: it and any staged files are removed.
- Editors and checkouts do not take the project lock. Each target is read
  just before it is touched; if it holds neither the expected text nor the
  new one, that text is copied to `.rw/conflicts/<time>/<path>` and the file
  itself is **left as it is**. The step records the committed text, and the
  next look at the disk (`catch_up`, the watcher, or the next open) records
  the outside text as an external edit after it. "Expected" is the text the
  session knows, so an edit it has not seen yet counts as outside text.
  A target deleted from outside is written again: there is no text to lose.
- `Session::take_conflicts` returns the copies made by commits and by the
  open since the last call; each is also a line on stderr and one of the
  commit's `warnings`. A `part_edit` whose own file was left that way answers
  `applied: false`.
- **A file the session has seen and not taken in is not written**
  (`refuse_unread`, for every commit). One that does not parse is refused as
  `invalid_input`. While one does not parse, `sync` holds back every other
  changed file too (`held_back`), because half of a checkout is no project; an
  edit of one of those is a `conflict` until the broken file is mended. Two
  things may still replace a broken file: a restore, which is how one is
  repaired, and a commit that writes the part lock, which is made and not typed.
- **Text that no step has is copied before it goes** (`keep_unrecorded`), to
  `.rw/conflicts/` and with a line in `warnings`: that of a broken file, and where
  a restore replaces or anything removes a file, also that of one held back or of
  one changed while nobody had the project open and read beside a broken file,
  for which opening records no step. A restore always goes through the journal,
  one file too, so that a save in that moment is met.
- An error after the commit point answers `outcome: "unknown"` and keeps the
  journal; the session finishes it before its next read of the disk or
  commit. Before that point an error leaves nothing behind.
- A read-only session writes nothing, so it does not finish a journal: until
  a writer opens the project it reads the files as the crash left them.
- Library files an import adds are written before the commit and are not in
  the journal.
- `HistoryStep.kind` is absent on ordinary steps. `fill` marks the row of a
  part built after the fact (below); the app's undo steps over it.
- `HistoryStep.parts` says what a step did to each custom part it changed. The
  features come from the documents before and after (`session/parts/step.rs`),
  so an edit by hand and a restore have them as a `part_edit` does; only that
  adds what the call expected and the new problems. A size somebody set
  (a field or a dimension in the feature's `sizes`, a parameter in `params`) is
  there with what it was: `from` and `to`, in mm, degrees or as a plain number,
  each worked out with the rocket of its own side of the step. A size that is
  written otherwise and comes to the same is left out, and so is one that came
  out otherwise because a parameter did: only the parameter was set. Steps of
  older versions have no sizes. A snapshot taken on opening
  has nothing to compare with and says nothing. `history_list` leaves them out,
  for they are long: `history_show` and `rw://project/history` have them.
- Tests stop a commit at every boundary with `journal::on_point`
  (`session/journal_tests.rs`), which exists in test builds only.

## Custom parts (`session/parts/`)

What a part comes out as is a row of `parts/parts.lock.toml`
([part-documents.md](part-documents.md#the-part-lock)). The kernel that makes
it is slow and may be missing, so there are two ways for a row to get there.

**With its edit.** The commands of `replayable` (`model_patch`,
`project_rename`, `component_*`, `history_restore`, `snapshot_restore`,
`part_edit`) and
`Session::edit_part` bring the rows they change, in the same step:

1. Under the lock, `commit_with` works out the next state and which parts it
   leaves without a row. If one is not in the cache it writes nothing and hands
   out a `BuildTicket`.
2. Without the lock, the ticket's parts are built into the cache, each after
   what it needs (`settle`, below). `model_get` and other edits go on.
3. Under the lock again, **the command runs from the start** (`drive`). Its
   preconditions are checked on the project as it is now, and its builds are
   found in the cache unless something they depend on moved; then it is another
   ticket. After three such moves it answers `busy`.

`execute_shared` and `edit_part_shared` do this for a shared session; the
dispatcher (`mcp/dispatch.rs`) must use them for any command in `replayable`.
`Session::execute` and `Session::edit_part` do the same while holding `&mut`.

**What is built is a use** (`rw_model::parts::PartUse`): a document at its own
values, which every document has, or at those a component of the rocket gives it.
`Rocket::uses` lists them and `PartUse::id` names one (`rail (length = 0.05 m)`)
in a ticket, a fill's title and a fault. `settle` takes them one at a time:

- A use needs the parts it is made with, and the placed parts that give a
  component it is made with its shape or its place (`Rocket::needs`). After each
  row the rocket is evaluated again (`Rocket::refresh`), since a part's length
  moves what is attached to it.
- A face of a typed component that a part is mounted on (`FaceUse`) is wanted like
  a use, and is measured before the next part is built: where a part is mounted
  can be part of what is made with it.
- A build that adds records to a document changes the key of every use of it. So
  a commit does not list what it needs beforehand: it brings everything that is
  pending by then and was not before (`Wanted::AllBut`). The document's own use
  goes first, and a build at placed values adds a record and never changes one;
  otherwise two uses would take turns.
- What was pending before a commit is left to the filler, but for a part that
  the commit puts into the rocket or gives other values: that one is built with
  it. A project that was just copied has an empty lock, and `rw call` has no
  filler beside it, so the other parts of such a copy stay pending until
  `rw part build`, an edit of them, or a session that stays open.
- The committed model is evaluated once more when a part is placed: its masses,
  places and `model_hash` are those of the rows.

Rows are kept for the rocket as it is, with its default configuration and
variant. One that gives a part other values reads `pending`.

A build that ends in a fault has written nothing. What the command then does:

| Command | No worker, or one of another build | Crash, deadline, memory |
|---|---|---|
| part edit | refused | refused |
| rocket edit | committed, parts pending, named in `warnings` | refused |
| `history_restore`, `snapshot_restore` | committed, parts pending | committed, parts pending |

**Later, in a fill.** Opening, a disk sync, `fmt`, and an import never build.
They write the headers of the lock again (`refreshed`, called by `take_in` and
`settle_parts`), in the step that records the change; a row that no longer fits
is then pending in every evaluator. `PartFiller`, a thread beside the watcher,
wakes on every session event, builds pending parts and then measures pending
faces one by one without the lock,
and commits each as a step of kind `fill`, if the part still has the key it was
built for. It writes nothing while a source file does not parse. A build that
ended in a fault is not tried again on its own until the part's key changes
(`Session::part_states` says `Failed`), or until `[cad]` sets another limit than
the one it ran past. Whoever asks for a build gets one more try
(`Session::build_again`); a missing worker is asked for again at
the next event. A face a part is mounted on is measured by the same rule.

A command that asks the worker something itself (`component_faces`,
`component_outlines`, a tool of the sketcher, an edit that mounts a part on a
face) goes by what the worker refused, and answers `invalid_input` without asking
twice (`PartCache::lasting_fault`). A crash, a limit that was passed or an answer
that cannot be read fails that call alone: the next one asks again. `Session::fill_parts` does one round in place.

With nothing pending, `PartFiller` has the parts drawn whose rows are there and
whose meshes are not, as in a fresh clone (`next_drawing`), each once in a
session and from the last part on, and then has the solids checked. Whoever opens
the project asks for the same meshes from the first part, of the other worker.
`PartCache` keeps the two apart: a build waits for its worker's turn and then
looks again whether another has made it (`turn`), and the filler passes over one
that is being made (`making`), so that none is built twice.

- A row the project has already is carried along: undoing to a state from before
  a fill keeps the numbers of a part that did not change.
- Rows no use refers to go with the next commit that writes the lock. A document
  with a pending use keeps its old ones: an edit by hand is often taken back by
  hand.
- A document that a component places is not deleted. `part_list` names those
  components (`placed_by`), and its `state` is about them too
  (`Session::placed_states`).
- A session that cannot write brings the headers in line in memory and serves
  that text in `files()`, so the preview agrees with it (`lock_on_disk`
  remembers what the disk has).
- An edit that makes a part use itself is refused (`RW-E078`). A hand edit is
  not: those parts read `cyclic` and have no row until it is undone.
- `.rw/parts/<build key>.json` keeps every answer of the kernel (`cad/cache.rs`):
  the newest 1000, never needed, only faster. What it said of a component or of
  solids together is kept there too (`PartCache::tell`), under a hash of the
  question. Beside those 1000 stays what is in use, on disk and in memory: what a
  running command or the filler has looked for (`PartCache::keep_all`), and what
  the last look at the rocket's solids was made from. A rocket with many parts
  needs more answers than the limit, and would otherwise ask for them in turns
  for ever. A command that misses an answer it was given ends with an error, and
  the filler notes it as one that cannot be kept. `.rw/cache/parts/<hash>.rwmesh`
  keeps the meshes that came with them (`cad/meshes.rs`), named by the hash of
  their bytes, up to 512 MB and 2000 files, least recently used out first. A caller that draws
  the part asks for lost ones (`want_meshes`); that ticket is `spare`: when it
  cannot be had the command goes on without the files. One whose bytes are not
  what its name says is removed by whoever looks for it, and so is made again
  (`MeshStore::has`). No reply holds a
  mesh: it holds the hash. Where the folder is a link, or the disk refuses a
  file, the session holds the meshes in memory. The app server gives the file out
  at `PART_MESH_PATH`, from the folder or else from the sidecar (the unlisted
  resource `rw://internal/part-mesh/<hash>/<from>`), and the page checks the hash before it draws
  (`viewport/kernel-source.ts`).
- **`part_edit`** (`edit.rs`) applies its ops to the document in memory
  (`ops.rs`), has the result built, and only then decides. A name that does not
  fit, an expectation not met, or a feature left in error ends in a reply with
  `applied: false`, and the plan is dropped. Because `drive` runs the command
  again after a build, all of this is worked out again on the project as it is
  then; nothing may be carried over from the first run.
- **Sketch tools** (`sketch.rs`): the op `sketch_tool` has the worker draw in a
  sketch of the draft, or change it, and takes the whole sketch it answers and
  its `next_id`. So a tool is a step like any other, and sees what earlier ops
  of the call did. Sizes come as text and the Session works them out as it does a
  parameter; ids and the shape's name are its own. The reply's `sketches` says
  what each tool did, and for the window has the sketch and how it solves. The
  worker's answer is kept as a build is, so a dry run and the write that follows
  ask once.
  - The tool `import` is the session's own (`bring.rs`): the worker never hears
    of the file, and solves the sketch with the curves in it like any other. The
    readers are in `src/linework/`, which knows nothing of parts. An agent can
    name only a file in the project's folder, because `part_edit` asks nobody
    first and the tools that read any file (`import_file`, `part_import_body`)
    always do; the window and the command line can name any. The file is read
    once more when the command is run again for the worker's answer, so what is
    written is always what the file has then.
- **`part_sketch`** solves one sketch, saved or as the window has it, at rest,
  with something dragged or after a tool, and writes nothing. It is the app's: no
  agent is told of it. `part_sketch_shared` frees the session while the worker
  solves. A frame waits for nobody: one that a newer one overtakes is a
  `conflict`. `more` in the answer means that the same request goes further.
  - **A frame costs only its answer.** An answer names the sketch it was about
    (`drawing`, a digest of the request), and a frame sends that name with `drag`
    in place of the sketch. The Session keeps the last four, each with the
    request to the worker written out (`cad/drag.rs`), so a frame reads no
    document and no file, digests nothing and writes nothing out again but the
    pointer's place. The worker is still sent the whole sketch: it knows nothing
    else. The answer leaves out `free`, `rules` and `frame`, which no drag
    changes, and is read once, from the pipe into the API's own type. A name the
    Session does not have, after a restart or four other sketches, is
    `not_found`, and the page sends that frame whole.
  - A change of the project in the middle of a drag is noticed without a digest:
    what the project is made of sits in an `Edition`, which counts how often it
    was replaced. The question is then worked out again and the drag goes on. A
    frame does not look at the disk as other commands do (`catch_up`); the
    watcher does.
  - What every call pays is paid sixty times a second here. The MCP layer adds
    no text beside `structuredContent` for this command, and nothing on the way
    may copy the tool list or the schemas.
  - A sketch the part does not have goes without `feature`; `after` and `before`
    say where it will come, which decides the parameters and planes it can use.
    The answer's `feature` is the id it will get if nothing else is added first.
  - `tool` asks what `sketch_tool` would do to the sketch in the request. It is
    the same question with the same checks, so what it answers can be saved as
    it is.
  - `frame` (`axes.rs`) is where the sketch lies. `rw_part::plane` works it out
    for the part's own planes, its origin and planes offset from them; for a
    sketch on the plane it is saved with, the last build has it. For the rest a
    bare sketch is built on the same plane, behind what comes before it, when
    the request has `place`: it is a build like any other and kept as one, and
    what is drawn, a flip and a turn ask for no other.
  - `Sketch::give_way` turns one of two lines that are to be square and are
    drawn along each other, here and in the ops that write a sketch, so that what
    is saved is drawn as it solves. The worker does the same for a saved document
    that was not.
- **`component_faces`** (`faces.rs`) is what the app needs to let a person pick a
  face of a tube, a fin or another of the rocket's own components: the names a
  mount may use, their frames, and a mesh whose faces have those names. It too
  is the app's alone. The worker names the faces and says where a point of each
  is, but sends no mesh of a component, so the mesh is `rw-solid`'s of the same
  shape, split where it has edges and where a flat runs into a round. A piece
  gets the name of the one face that has its point there and the same area;
  otherwise it has none, and the face says `drawn: false`. The two sides of an
  airfoil are such faces. `measured` has each face a mount can use as the row the
  lock gets once a part is mounted there. The in-page core takes the rows beside
  the sources (`faces` of `applyAndEval`), and so puts a part that is being
  placed on such a face where the written one goes, to the bit. A row names the
  solid it was measured on: a draft that changes the component has the part wait.
- **`component_outlines`** (`outlines.rs`) says what of such a component a sketch
  can project, as curves in the sketch's axes, for the app's Project tool: an
  agent uses the names it knows. All of the component's edges and flat faces go
  to the worker in one sketch, and `unseen` of its answer has those that cannot
  be projected. The worker is sent the
  component where it is in the rocket, in the rocket's axes, and takes those for
  the part's ([part-documents.md](part-documents.md)). `rocket` says so, for a
  page that draws the rocket round the part: placing it where a component has
  put the part would show edges where they are not projected from.
- **What a person has to agree to** (`guard.rs`): a call that deletes a part, or
  more than half of its features, or restores a version without them. A command
  cannot raise a prompt, so the MCP server asks `Session::preflight` first,
  keeps the question (`mcp/preflight.rs`) and runs the approved call with it. An
  answer names the call and, when a person gave it, the project revision. Each
  attempt works out again what would go, and an answer that does not fit is a
  `conflict`, because Lecturn reads an approval request once for a call and
  cannot be asked a second time inside it. An approval that names a request
  whose question this process never asked (its owner has left the project) is
  one too: what the person saw is not known. A call with no approval context has
  to carry `confirm_delete`; one from the window does not, since the person
  made it.
- `part_names`, `part_measure` and an export of a part ask the kernel about the
  finished shape, which may have to be built first. They are in `replayable` for
  that. What was built for them is filed at once, as a fill
  (`Session::file_built`), before the answer is worked out, so that the revision
  they answer with is the one the part keeps. A read-only command of the CLI
  has a session that cannot write and no filler beside it: when it had a part
  built, `Conn::call` opens a writer and runs it again on the cached result. A
  dry-run export does not: it writes nothing.
- **`part_build`** (CLI only) is one round of the filler in place, which also tries
  once more what ended in a fault, the questions about solids with it. Without an
  open project nothing else brings the rows of a hand edit, or of a component's
  own values.
- **`set_param`** refuses a new name nothing in the resulting document uses
  (`ops.rs`, `unasked`), unless the op says `add`: a misspelt name would be
  taken without a word.
- `accept_rebuilt` is an op of `part_edit` and `part_states` is the `state` of
  `part_list` and `part_get`; neither has a tool of its own.
- A custom part's STEP is written by the worker, whatever backend this build
  has (`export.rs`). STL and 3MF are written by the mesh writers of
  `export_parts.rs` from the worker's mesh. DXF and SVG are written by theirs
  from the outline of a plate (`flat.rs`), where a B-spline becomes points at the
  tolerance. So `writable_formats` of such an export is `stl`, `3mf`, `step` in
  every build, and `dxf` and `svg` for a part that is flat. A dry run asks that
  for every format; when nobody can answer it goes on, and says so.
- **`export_file` with `assembly`** (`assembly.rs`) has the worker write the
  rocket, or some components, as one STEP file at design placement, typed
  components alone too: the STEP backend writes one solid a file. Each copy is a
  solid under the name its own export would give it. The bodies the worker says
  it wrote are compared with the evaluated project (names, boxes, and the volume
  of custom parts) before anything is written.
- **Another kernel**, or another release of ours around the same one: the pin has
  our patches and our own revision in it ([part-documents.md](part-documents.md)).
  A row built with another pin stays current. When nothing
  is pending the filler builds such a part again and compares (`upgrade.rs`,
  `differences`): body count, volume, centre, box, names, and the mate frames, by
  which a mounted part sits. Within the tolerance nothing is said but `agrees`.
  Otherwise the part `Differs`, each difference is told in words, and with the old
  build still in `.rw/parts` also which names went and which features fail now.
  `Session::accept_rebuilt` takes the new numbers of all its uses as an ordinary
  step, and compares them first where no filler has: `rw part edit` is a session
  of its own. What was found outlives its session: a session that opens compares
  again with the builds that are kept (`recall_comparisons`), which builds
  nothing. A part this kernel cannot build at all is told too (`cannot_build`)
  and has nothing to accept. Why it could not is in `<build key>.failed`, for
  the next session to say; it is tried again by the next that builds, since a
  deadline on a busy machine is no property of the part. Nothing of the project
  is written over by any of it.
- **Checking solids** has a section of its own, below.
- Tests: `session/parts/tests.rs`, and `tests/commands.rs` and
  `tests/placed.rs` beside it (a kernel in
  the process that can fail, or change the project while it works),
  `tests/cad_worker.rs` (a real process),
  `crates/rw-cli/tests/parts.rs` (the whole program with a stand-in worker),
  and `crates/rw-wasm/tests/native_equiv.rs` (both evaluators).

### Checking solids

Whether custom parts run into what is near them, fit their tubes, keep their
holes clear and can be printed is asked of the kernel (`parts/solids.rs`), and
judged by `rw_check::solids` with the limits of `[cad]` in `rocketwright.toml`.
The findings are ordinary diagnostics, and the numbers behind them are
`CheckReport.solids`. A rocket without a custom part has neither.

- **A check never asks the kernel.** `Session::solids` works out the questions,
  takes the answers that are kept (`PartCache::told`), and with one missing says
  `state: pending`. So the check that runs under the lock at every commit stays
  fast.
- **One question, one request**, in the axes of the part it is about, with the
  solids beside it told from that part. An answer then holds while the whole
  assembly moves, and one that takes too long costs no other. Only pairs with a
  custom part in them, whose boxes come near, are asked about.
- **The room of a part** (`parts/room.rs`) is to the nearest wall over its whole
  length, not to the bore of its tube alone: a coupler or a shoulder that reaches
  over the last 10 mm of a part is what it has to pass. Each straight stretch of
  a bore around the part (`ComponentGeometry::inner`, and the round holes along
  the rocket of other custom parts) is one `bore_fit` of the real part.
  - Whether the part runs into something is the meeting's to say. A part that is
    wider than a ring without overlapping it is around it, and the ring is no wall.
  - Two custom parts of which one is mounted on the other are joined, and neither
    is a wall of the other.
  - A wall that tapers (the cavity of a nose cone) is left out, because a cylinder
    does not say how far it is. That would take an ask for the distance of two
    solids, which the worker does not have.
  - The tube is the nearest one above the part that has the part's middle in its
    bore: what hangs on a motor tube may be beside it. A part that is in none is
    measured against the last, unless it, or what it is fixed to, was put on the
    outside of the airframe (`meant_outside`): the outer wall of a tube inside is
    not that. `RW-W152` is the static check's and goes by
    where the part is, not by `attach`.
  - `RW-E159` goes by `tube_clearance`. What is in the tube and in the way is
    `RW-E158`, once.
- **Who asks.** `design_check` always waits for the answers, and so do the edits
  of an agent or the CLI that change the model (`waits_for_solids`): the ticket
  has `Task::Solids`, and the command runs again when they are kept. An edit from
  the window does not wait, nor does `part_edit`; there the filler asks, some at
  a time, and announces the new check (`URI_CHECK`). `rw part build` does not
  ask. A dry run with `solids` waits whoever sends it, so that the page can say
  how a part fits before it is placed. That is not for each move of a drag: a new
  place of a part in the lit rocket took 4 to 7 s, and 14 to 20 s for one that
  carries four others (real worker, session in a debug build, loaded machine).
- **A check of a rocket that is not in the files** (`set`, a variant or a
  configuration; `what_if.rs`) has the parts it changes built first, as a dry run
  of the edit would, and the report, the questions about solids and the quick
  flight all use those rows. They stay in the cache and never reach the lock. A
  part the kernel gives up on does not stop the check: it is `RW-W151`, with the
  reason as its hint, since nothing will build it later. `Rocket::with_options`
  carries the overrides, so a part's values and its key are of one rocket. With
  `part`, what is wrong with the override itself is always in the report.
- **A delta compares like with like.** While either of two reports still waits,
  `comparable` leaves the findings about solids out of the difference, so an
  edit does not seem to have solved what was only not looked at yet.
- **A part without one of its features** (`RW-E160`) is found in its build, which
  a row of the lock says nothing of: a check in a fresh clone has the placed
  parts built for it. `refuse_failed` keeps such a part out of every export and
  preview.
- **A worker that is not there** is one warning for the project (`RW-W158`,
  `state: unavailable`). A question that ran into a fault is remembered with its
  reason and is a warning by itself. The session does not ask it again on its own
  until something about the question changes, or `[cad]` sets another limit than
  the one it ran past (`limit_worker`, which makes the report again too).
  Whoever asks has it asked once more (`Session::doubt_solids`): each
  `design_check` does that before it waits, and `part_build` leaves it to the
  filler. What ran past a limit takes as long again, so the check of an agent,
  which checks after every edit, passes over that.
- The page's own evaluator has no kernel, so its check has no such findings.
- The stand-in's shapes are made up, so what it says of them is made up too. It
  finds nothing unless a document has `double: solids` in its text
  (`bin/double/quiet.rs`).

## People and agents on one project (`session/coedit.rs`, `copies.rs`)

The session is where a person's edits and an agent's meet, so it says who is at
what. None of this is written into the project.

- `rw://project/writing` lists the `part_edit` calls that are on their way, with
  an update when one begins and when it ends. A dry run is not in it. The filler
  does not wake on those updates.
- `part_draft` is the app's word for the parts a person has open with unsaved
  changes, always the whole list. An edit of such a part by anybody but the
  window has `draft_open: true` and says so in its `summary`; it is not refused.
  The list goes with the connection that sent it (`Hub::drop_conn`). The app
  server sends one for all of its windows, without those of a window that closed
  or that left the project.
- **Copies.** Before the first write of an agent's turn the sources and library
  files are copied to `<user data>/copies/<project>-<hash of its path>/<id>/`,
  outside the project, since an agent with a shell can delete `.rw/` with the
  rest. A turn is the `threadId` and `turnId` of `lecturn/context`; a client
  that sends no turn has no copies. The turn's own edits of files by hand come
  before its first tool call and are in the copy. 50 stay for each project. A
  copy that cannot be made is a warning on the edit, which goes on. The folder
  is `RW_USER_DATA_DIR` or the app's own (`rw-cli/src/userdata.rs`); tests set it.
- `snapshot_restore` puts the sources back as one step, and the library files.
  The history does not hold those, so an undo does not bring them back: one that
  came later stays, and what was in one that is replaced is copied to
  `.rw/conflicts/` first, which `warnings` says. A source that did not parse when it was copied stays
  as it is now. Parts that the copy does not have are deleted, which asks as
  `history_restore` does (`guard.rs`). The step says in `copied_after` which step
  the copy was taken after, so that what the history tells of that state holds
  again. The copy names that step by its commit: a history that was deleted and
  began again has another one under the number, and `copied_after` is then absent,
  as it is for a copy without the commit.
- `part_draft`, `snapshot_list` and `snapshot_restore` are the app's, and
  `rw snapshot` has the last two. They are in no `tools/list`, and a call that
  Lecturn proxied is told they are unknown.

## Lock and forwarding (D4; `lock.rs`, `forward.rs`)

- `.rw/lock`: exclusive `flock` for the owner's lifetime, record
  `{pid, socket, started, agent_only?}`. The kernel drops the flock on any exit (`kill -9`
  included), so a stale record never blocks. The file is never unlinked
  (unlinking a flocked file lets two owners lock different inodes).
  `agent_only` says every client still attached is a Lecturn agent's tool
  process (or none is left); the owner rewrites it in place whenever a client
  comes or goes. The desktop app's Recent list reads such a project as free,
  because it is not open in another app or terminal. Closing a project the app's agent is
  attached to leaves exactly that: the owner drains for the relay, is ended
  two seconds later by the MCP SDK's close, and the agent's relay takes over
  as owner. Reopening relays to that owner on the first attempt; it stays the
  one writer throughout.
- Second owner: `RW-E007 locked-by <pid>` (`ApiErrorCode::Locked`, exit 2).
- The sidecar (`rocketwright mcp`, `mcp/relay.rs`): every instance is a relay
  front. The first takes the lock, binds the socket (a bind failure drops the
  lock and retries), then opens the session and the watcher; its stdio talks
  to an in-process server. Later instances relay their stdio to the owner's
  socket unchanged (`clientInfo.name = "rocketwright-relay"`, origin `mcp`, so
  no CLI-only commands). When the owner goes away a relay re-runs the election
  (promote or reconnect) and replays `initialize`, `initialized` and its
  subscriptions. Calls lost with the owner: read-only ones (catalogue
  `read_only`, read-only MCP methods) are resent once; mutations get
  `unavailable` with `outcome: "unknown"` (they commit before replying, so
  check `history_list` before retrying). Once the new upstream answers, the
  relay sends `resources/updated` for each subscription and
  `notifications/rw/upstream-changed`, on which `ProjectHost` resyncs its
  mirror. An upstream that closes without answering processed nothing, so
  its calls are resent without using up the retry. This happens on Linux:
  the kernel releases a dead owner's files newest first, so its relay
  connections close while its listener still accepts and its flock is
  still held, and a relay that re-elects in that window reaches the dead
  listener's backlog. Test hooks (`RW_TEST_HOOKS=1`): `RW_TEST_EXIT_BEFORE=<tool>` /
  `RW_TEST_EXIT_AFTER=<tool>` make the owner exit around a call. An owner whose stdio client leaves drains: it serves while
  relays are attached or jobs run, then exits. A `--no-socket` owner makes
  later instances exit 2 (`RW-E007`). `--list-tools` prints `tools/list` and
  exits without the lock; `--hide-project-create` drops `project_create` from
  that list (the app's Lecturn registration passes it, on `listArgs` only). A
  call carrying `_meta["lecturn/approval"]` is refused for `project_create`
  whatever the flag, because a paired server can hold an older registration. Socket paths over 103 bytes fall back to
  `$TMPDIR/rw-<hash12>.sock`, recorded in the lock. `RW_MCP_TRACE=1` logs the
  role on stderr. Before a `tools/call` with arguments reaches the owner,
  the relay holds it until the owner's own `tools/list` answers, then
  checks it there (`owner_check`): a field the owner lists passes (a newer
  owner's), one it does not is refused (an older owner would ignore it),
  and an owner that lists nothing or fails to vouches for no field. The
  relay's own requests use ids starting `rw-relay:`; a client request with
  such an id is refused, so no answer is ever taken for the other's. A directory without `rocketwright.toml` gets no session:
  contract-fixture doubles only (the app's offline tests). The server tests
  cover both: empty temp dirs (doubles) and copies of `fixtures/simple`
  (`tempProject(prefix, seed)`; real Session and check).
- CLI (`rocketwright call [--project D] [--label L] <tool> '<json>'`, the M1.30
  commands build on `forward::run`):
  - lock held + socket reachable: forward over `.rw/sidecar.sock` with
    `_meta["rw/origin"]="cli"` (CLI-only commands are allowed on the socket);
  - lock held + socket unreachable: exit 2, nothing written (no lock fallback);
  - no lock: in-process session (writer for non-read-only commands).

## History (D2/D3; `history.rs`)

- Private bare repo `.rw/history.git` (gix, opened isolated), one linear ref
  `refs/rw/history`, `commit_as` with CAS retry (first parent must be the head).
- A blob is the file byte for byte, also of a file that is not UTF-8. The session
  works on text, so `text.rs` stands a private character in for each such byte
  when a file is read and turns it back wherever one is written: an edit, a
  restore, a journal, a copy. Use it in place of `from_utf8_lossy` and
  `as_bytes` for the text of a source. Steps from before this have U+FFFD
  there; a restore takes such a text for the file it was made from
  (`Session::writes_to`).
- A source that does not parse is in no model, but it is in the project, so a step
  never lists it as deleted (`Session::to_record`): a step has the text it last
  had, also when it was broken before the project was opened (`last_good`, from
  the head step). Where no step has any, the trailer `Rw-Unread: [<path>...]` says
  that it was there, and a restore of that step leaves it as it is.
- Commit message trailer `Rw-Step: <HistoryStep JSON>`; `.rw/history/steps.jsonl`
  is a cache rebuilt from the trailers when it does not end at the head.
- Revisions: `refs/rw/rev/<NN>` -> commit (parent = tagged step) with an
  `Rw-Rev:` trailer `{number, name, step}`; never on the linear ref.
- Versions: `live`, `HEAD`, `step:<n>`, `rev:<NN>`, `commit:<sha or prefix>`.
- Never touches the user's repo (I15; test with a dirty index and 10 steps).
- `RW_CLOCK` pins step time (and run `started`): RFC 3339 UTC (`2026-10-15T14:04:00Z`) or Unix seconds.
- `rw --snapshot-label <title> <cmd>` titles the snapshot step an in-process
  writer records on open (`Project opened` / `External edit` by default;
  `SessionOptions::with_snapshot_title`). Ignored when forwarding to a live owner.
- `history_tag` takes an optional `number` (`rw history tag <name> [version]
  --number N`); it must exceed every existing revision number.
- `fixtures/research-vehicle/seed.sh` builds its history this way (M1.55, D10a).

## Watcher (`watch.rs`)

- `notify` + `notify-debouncer-full` at 200 ms. Event kinds are not trusted;
  any batch touching a source or library path, or a directory that can hold
  them, calls `Session::sync_settled`, which compares content (own-write
  set, last-good texts) and re-reads. Directory events count because inotify
  watches a new directory only after it has seen it appear (files created in
  it before then send nothing), and a directory moved in or out reports only
  itself. Access events do not count, except a close after writing: inotify
  reports every `open`, including the sync's own reads, which would wake the
  watcher again.
- Nothing is applied while a changed source was modified less than 200 ms
  ago: a batch for another path (or an older event; the debouncer drops data
  events right after a create or rename-into-place) can fire in the middle
  of an in-place save, whose truncated, empty file parses. The watcher syncs
  again once the file has been quiet for 200 ms.
- A file that does not parse keeps the last good model and reports
  `RW-E001`/`RW-E002` in the check report until fixed. No step meanwhile.
- External steps carry `origin = watcher`. A forwarded CLI write and its
  watcher echo are one step.
- The watcher is late by design (200 ms after the last event), so every
  command also catches up first: `Session::catch_up` runs at the top of
  `Session::execute`, at the start of an export and at the write that ends
  it (the solids are built without the lock), and before a preview. It
  compares each source and library file's size and modification time with
  the last look and, only on a difference, calls the watcher's
  `sync_settled` (content compare, `origin = watcher`), waiting up to 1 s
  for a file still being written. A time within 2 s of the last look is
  not trusted (coarse file-system clocks). Nothing changed costs one
  listing of the project's folders.

## Runs and jobs (M1.28; `runs.rs`, `jobs.rs`, `session/runs_cmd.rs`)

- `run_id` = first 12 hex of blake3 over the JCS form of `{model_hash,
  config, sim, motors (curve sha256s), engine?, core_version, aero_revision,
  seed, integrator}`. Same inputs, same id: `simulate` answers a cache hit
  (`cached: true`, no job) unless `force`. `aero_revision` is
  `rw_aero::AERO_MODEL_REVISION`: bump it in any change that alters a
  coefficient `rw-aero` returns for the same model and flight state, because
  the workspace version does not move with a physics change and the cache
  would keep serving the old flight. A flight manifest's `core_version`
  records both (`0.1.0+aero.6`; revision 6 is the linear pitch damping).
- `runs/<sim>/<id>/{manifest,summary,events}.json` + `series.csv` (header of
  `SERIES_COLUMNS` names, `t` first; the sim's `series_dt` grid plus exact
  event rows, 9 significant figures). Written into a hidden temp dir, then
  renamed. `summary.json` is canonical (sorted keys, 6 s.f.) and byte-stable;
  only `manifest.json` has wall-clock fields (`started`, `wall_time_s`).
- `run_list`: one entry per sim (its latest run), followed, when there is one,
  by the run that latest replaced (the newest earlier run on another model),
  with `superseded_by` = the latest run id, so an edit's before and after
  compare (B4(a)). The web keys such rows `<sim>@<run id>`; a rerun of a plotted
  sim plots the pair.
- Status is computed: `running` (an active job), `failed` (the sim's newest
  job failed), else `complete` when the manifest `model_hash` equals the
  current model's and, for a flight, its `core_version` equals the current
  one (so a run from before a physics revision lists as `outdated`),
  otherwise `outdated`; `not_run` without a run.
- `JobQueue`: up to 2 workers started on demand. The flight (aero, mass,
  `rw_sim::simulate`) runs on a worker, never on the MCP loop or under the
  session lock. Listeners hear every state change and each 10 % of progress;
  the sidecar maps them to `notifications/resources/updated` for
  `rw://jobs/<id>` and `rw://runs/index`. No `notifications/progress` is sent.
- Test hook (I12): `RW_TEST_HOOKS=1 RW_TEST_SIM_DELAY_MS=<ms>` delays a job.
- `run_diff` with `golden`: rows per `OR_SUMMARY_KEYS` (+ the static keys
  from the check of the run's config when the run is current); tolerances
  from `tolerances.json` beside the golden (case group), overridden by `tol`;
  setup mismatches (conditions hash, config id, sim name, motor digest)
  unscore every row.

## Exports and the lock (`session/interop_cmd.rs`, `export_parts.rs`)

What the CAD worker writes (`part`, `assembly`) runs as a `replayable` command,
above. Any other part export, or the whole rocket as STL or 3MF, takes the session lock
twice and builds between the two, so a STEP build of up to a minute never
holds `model_get` or a patch:

1. `export_start`, under the lock: the gate, the evaluated model with the
   load errors of source files that do not parse added to its diagnostics
   (a file that does not load is out of the model, so the export answers
   with its error), the model check (an error in what the export is built
   from refuses it; one in a sim, config or engine refuses nothing, and an
   id that is none only a STEP assembly, which names its solids by it), the
   plan, the approval, and every destination judged where it lands
   (`targets`). It returns an `ExportTicket` with the model hash it saw.
2. `ExportTicket::compute`, without the lock: every solid and file, or the
   bytes the one-entry cache kept for the same plan.
3. `export_end`, under the lock again: a write needs a writable session and
   the same model hash (else `conflict`, nothing written). Then `deliver`
   judges every destination again: a folder on the way that was replaced
   meanwhile (by a link into the project, or another folder) is a
   `conflict`. It makes the missing folders, asks the disk whether two
   names are one file (a hidden probe per name: case, Unicode form), and
   only then writes each file atomically, judging it once more just before.

`ork`, `rasp`, `glb` and `csv` are computed and written in step 1; an error
that names no component (a missing include, a parameter, a file that does
not load) refuses them too. A sidecar that quits while a build runs leaves
with `_exit` (`rw_project::leave_if_building`): a normal exit would destroy
the STEP kernel's statics under the worker thread.

## CLI and MCP bodies (M1.30, M1.31; `crates/rw-cli`)

- `rw <cmd>` builds tool arguments and runs them through `forward::Conn`
  (socket to the live owner, else an in-process session). `--json` prints
  the tool output; exit 0 clean, 1 failure (check errors, `--strict`
  warnings, failed diff/sim, not-found/conflict, an edit that leaves
  errors), 2 usage or I/O (`ApiErrorCode::exit_code`; clap usage errors).
- `rw render --view profile|fin|stations|anchors [--imgsize WxH]`: rw-draw SVG
  rasterized by resvg; `--imgsize` gives the exact PNG size (scaled to fit,
  centred on white). Files `renders/<config>.<view>.{png,svg}` and
  `renders/manifest.json`, written through `Session::write_outputs`.
- `rw render --view iso|top|side|front|rear [--imgsize WxH] [--explode s]
  [--scheme check|pbr]` (RL3, `render3d.rs`): the session pipes the IF8
  `RenderRequest` to `rocketwright-render` (`$RW_RENDER`, else beside the
  binary, else the app bundle; none → exit 2 with a hint) and writes the
  returned PNG (the tone-mapped sRGB canvas output) to
  `renders/<config>.<view>.png` plus the manifest. WebGL2 or a fallback
  adapter → exit 2 unless `RW_RENDER_ALLOW_SOFTWARE=1`. See `spikes.md` RL3.
- `rw import ork` into a folder with no project writes `--display-units` like
  `rw init` does, overlaying the import's default mm and g in the one
  creating step; inside an existing project the flag is refused.
- `rw init` writes an embedded template (`templates/`, via `build.rs`) and a
  `.gitignore` with `.rw/` and `artifacts/` (added to one already in the folder;
  an existing project's is never changed), then records the initial step. It and a
  project-creating `rw import ork` refuse, naming the files, when a new file
  would land on something already in the folder; a dry run refuses the same
  way. `rw init`'s exit code reports creation only: the strict check's status
  is in its output, because a new project can fail it by design.
- MCP: every tool runs on the real session, including `import_file`/`export_file`
  (M2.5/M2.6), `engine_design`/`engine_simulate` (M4.6), and `cfd_import`
  (M5.4, R6.15: `crates/rw-project/src/cfd.rs`, the record in
  `runs/cfd.<id>/<run>/`). The ThrustCurve tools are the exception that
  keeps the session offline: `thrustcurve_search` runs in rw-cli
  (`src/thrustcurve.rs`) without the session, and `thrustcurve_fetch`
  downloads there, outside the session lock, then saves the bytes through
  `Session::import_motor_bytes` (the `import_file` motor path plus a
  `[lib.source]` record) as one step. Contract-fixture doubles answer only
  when the sidecar has no project. Descriptions (`mcp/descriptions.rs`) say when to
  use each tool and show the `CheckDelta` shape on mutating tools; `render`
  also returns the PNG as image content.
- Pictures of custom parts (`part_render`, S6): the session makes a
  `rw_api::SceneRequest` (C9): mesh keys with poses and looks, a camera, a
  section plane. `draw3d.rs` rasterizes it in the process, on the processor, so
  it needs no renderer, no GPU and no window, and works in a build machine. The
  file is `renders/parts/<part>.<hash of the request>.png`; the newest 200 stay.
  With `look: night` the emitting faces of each item become up to 24 lamps, lines
  that shine to one side or all round (`draw3d/night.rs`), and the light given
  off is blurred over the picture. As in the app's `night.ts` no lamp casts a
  shadow and the strengths are set by eye; the two pictures are alike, not equal.
  The part is built outside the session's lock when its meshes are not at hand.
  With no worker its row's box is drawn, marked, and `notes` says so.
- A written `part_edit` answers with a picture too (`visual`, not for the app's
  own edits, which it draws itself): the part cut through a face the step made
  or changed, in `renders/steps/`. `session/parts/step_picture.rs` chooses the
  plane (the one through the middle that shows the most, when most of the part
  is new) and the frame: 640 px wide and 112 to 224 high, as high as the part
  needs. A part that would stand in a narrow column lies down, and one too thin
  to see, or what changed in it, is taken from nearer by. It is drawn on the
  app's dark ground (`ScenePaper::Dark`): the cut in the grey of the viewport's
  cut rocket with a light outline, what is behind it faint, and what the step
  made or changed in the accent, lighter. The step card shows it on the same
  ground, `#171c20`, which both files name, with a key to the accent under it,
  `#4fd8cc`, which both name too. It stands beside the numbers, 88 px high,
  cropped by the card to what differs from the picture's corner, so that the
  whole card is about 200 px at the pane's 352 px and the request stays in view
  above it. What can be long (threads, sketches, issues that are there) is
  under both, and the numbers of the rocket that changed are one line that
  opens. The tick after the measured numbers is the engine's answer to
  `expect`, not the card's comparison. `visual.marked` is false when the
  picture has nothing in the accent (most of the part is new, or the build did
  not say what made a face), and then there is no key. It is drawn after the
  commit, outside the session's lock, from the meshes the build left; it builds
  nothing and its failure fails nothing. It costs 70 to 100 ms of processor
  time on the electronics sled (release speed, a loaded M-series laptop), most
  of it in the rasterizer.
- Pictures of the rocket with custom parts in it, or cut, or with something
  hidden or clear (`render`), go the same way (`session/parts/rocket.rs`). The
  other components are meshed by `rw-solid` one at a time, so that one that
  cannot be made falls back to `rw-geom` alone, with a note. These meshes are
  named by their hash like the worker's and stay in memory. Files are
  `renders/views/<config>.<view>.<hash>.png`, not in the manifest, newest 200
  kept. `rocketwright-render` still draws every other 3D view, and `compare`.
- No render tool goes to the window. `viewport_show` is the one agent op whose
  purpose is to change what the person sees; it is refused over an unsaved edit.
- `part_import_body` (`session/parts/body.rs`) has the worker read the file
  before the project has it, outside the lock like any other question. That the
  file cannot be used is an answer too, told once and then forgotten, so a retry
  asks again. The commit builds nothing (`Missing::Leave`): the parts made with
  the file are left `pending` for `rw part build` or the open project. The text
  of a STEP file is held once, in the store, as the bytes of a font are in the
  library. `Session::give_files` gives the part cache weak references to both, by
  digest, from which `PartCache::request` fills the payload of a request. A file
  that was replaced after the request was planned is a `conflict`, never a
  request without it.
- `part_place` is a patch of the rocket (`session/parts/place.rs`) and commits
  as one. A dry run works its `sits` out a second time, because a preview's
  model is not kept.
- Window renders (`viewport_render`, `plot_render`): the app server stores
  each PNG through the internal `render_store` (`mcp/store.rs`) at
  `renders/window/<op>.<sha256 prefix>.png`. Each store keeps the newest 50
  files of that op by mtime and deletes the rest (`Session::prune_outputs`);
  storing an existing picture again makes it the newest.

## Verification

```
cargo test -p rw-project --test cad_worker
for f in layout:: session:: journal lock:: history::; do cargo test -p rw-project --lib $f; done
cargo test -p rw-project --test watcher -- --test-threads=1
cargo test -p rw-cli --test forward
cargo test -p rw-project --lib runs:: jobs:: create::
cargo test -p rw-cli --test cli_e2e --test mcp_contract --test mcp_notify --test mcp_jobs
```
