/** Shared types for the app store slices (M1.48). */
import type {
  CheckDelta,
  CheckReport,
  EmbedThread,
  EvaluatedModel,
  JobInfo,
  MutationOut,
  PageId,
  PatchOp,
  ProjectSnapshot,
  RpcHelloFrame,
  RwRef,
  schema,
  SimulateOut,
  ViewId,
} from "@rw/contracts";
import type { Look } from "../viewport/look.ts";
import type { DryState, PanelOptions, PartFormat } from "../pages/fabricate/model.ts";
import type { SeenSizes, SeenSteps } from "../pages/parts/coedit.ts";
import type { FeatureForm, Ref, Values } from "../pages/parts/featureForm.ts";
import type { Fix } from "../pages/parts/featureText.ts";
import type { Topo } from "../viewport/topo.ts";
import type { RpcLike } from "./rpc.ts";
import type { PreviewCore, WasmStatus } from "./wasm.ts";
import type { DeepReadonly } from "./deepReadonly.ts";
import type { P2, SketchFields, Solved } from "../pages/parts/sketch/model.ts";

export type { DeepReadonly };

export type ConnectionState = "idle" | "connecting" | "open" | "closed" | "error";

/** Read-only mirror of the server's ProjectHost (I1: the UI never owns project files). */
export interface ProjectSlice {
  projectId: string | null;
  connection: ConnectionState;
  hello: RpcHelloFrame | null;
  /** Deep-frozen; replaced per key by `project.patch` pushes. */
  snapshot: DeepReadonly<ProjectSnapshot> | null;
  subscriptionId: string | null;
  error: string | null;
  /** Subscribes to `projectId`, loads threads, and loads + handshakes the wasm core. */
  connect(client: RpcLike, projectId: string): Promise<void>;
  disconnect(): void;
  /** `library.search` on this project; throws when no project is connected. */
  searchLibrary(query: schema.LibrarySearchIn): Promise<schema.LibrarySearchOut>;
}

/** Unsaved UI edits previewed through rw-wasm (and sidecar dry runs). */
/** What a write answers: where the model is now, and the step it recorded, if it did. */
export type Landed = Pick<MutationOut, "model_hash" | "step"> & Partial<Pick<MutationOut, "warnings">>;

export type DraftSolids =
  | { state: "checking" }
  /** `diagnostics` is all the check would say of the rocket with the draft written. */
  | { state: "done"; report: schema.SolidsReport; diagnostics: schema.Diagnostic[] }
  | { state: "failed"; message: string };

/** The custom part a draft places: the one the Placement panel is on, by the id the component has or will have. */
export interface DraftPlacement {
  of: Placing;
  id: string;
}

export interface DraftSlice {
  ops: PatchOp[];
  label: string | null;
  /** The draft is the Placement panel's, and only its tick writes it: `mutate` and a page change leave it alone. */
  placement: DraftPlacement | null;
  /** `model_hash` the draft was started on. */
  baseHash: string | null;
  /** The model changed underneath the draft (another writer committed). */
  stale: boolean;
  /** WASM `apply_and_eval` of the draft (null without a ready preview core). */
  preview: EvaluatedModel | null;
  /** Static check of `preview` (live CG/CP while editing), when the core provides it. */
  previewCheck: CheckReport | null;
  /** The check is left to the sidecar's dry run: this rocket's motor is one the WASM core cannot load, or a part is put on a face that nobody has measured. */
  previewDeferred: boolean;
  previewError: string | null;
  /** Sidecar `model.patch` dry-run delta for the current ops. */
  delta: CheckDelta | null;
  /** How custom parts would fit and meet what is near them with the draft written; null until somebody asks (`compareSolids`). */
  solids: DraftSolids | null;
  pending: boolean;
  error: string | null;
  engine: WasmStatus;
  edit(ops: PatchOp[], label?: string, placement?: DraftPlacement): Promise<void>;
  discard(): void;
  /** Rejects for a placement that is out of date or does not work: it says all of where the part is, so it would undo another writer's. */
  commit(): Promise<MutationOut>;
  /** A direct edit that left the draft open has landed as `hash`: tries the draft on the rocket as that left it. */
  rebase(hash: string): void;
  /** The files under the open draft are others now: draws it on them. */
  redraw(): void;
  /** Resolves when no commit is on its way, to the `model_hash` the mirror still has to show (a landed write whose push has not come), or null. */
  settled(): Promise<string | null>;
  /** A direct write answered with this: `settled` and `stepDue` report it until the push that shows it arrives. `restored`: it went back to an earlier state, and all it says is told. */
  noteLanded(out: Landed, restored?: boolean): void;
  /** The last step a write of ours recorded, while the mirror's history does not have it yet. Not every step changes `model_hash`: the name of a part's feature does not. */
  stepDue(): number | null;
  /** Has the CAD worker compare the shapes as the draft has them, into `solids`. It takes seconds: ask once the draft has come to rest. One comparison runs at a time, and the answer for a draft that changed since is dropped. */
  compareSolids(): Promise<void>;
  /** The measured faces a part may be put on, for the preview: one that waited for its face is drawn again with them. */
  lendFaces(faces: readonly schema.LockedFace[]): void;
  /** What `ops` would do, written nowhere; leaves the open draft alone. */
  dryRun(ops: readonly PatchOp[]): Promise<MutationOut>;
  /** Commits one direct edit after settling any open draft; rejects with a user-facing message. */
  mutate(ops: readonly PatchOp[], label?: string): Promise<MutationOut | null>;
  /** Deletes a part (and `also` any more parts), what is attached to them, and their motor and deploy entries, as one step; settles any open draft first. */
  removeComponent(id: string, label: string, also?: readonly string[]): Promise<MutationOut>;
}

export type SelectionSource = "tree" | "viewport" | "inspector" | "chat" | "table" | "diagram" | "history" | "agent" | "check";

/** One selection model shared by tree, viewport, inspector, tables, and chat chips (C §5.1). */
export interface SelectionSlice {
  refs: RwRef[];
  source: SelectionSource | null;
  /** Bumps on every effective change (sync loops compare it). */
  seq: number;
  select(refs: readonly RwRef[], source: SelectionSource): void;
}

export type Units = "mm" | "cm" | "m" | "in";

export interface UiSlice {
  page: PageId;
  tab: string | null;
  view: ViewId;
  /** 0..1 */
  explode: number;
  /** Whether the last explode change asked for the eased animation (M3.2; the slider jumps). */
  explodeAnimate: boolean;
  section: boolean;
  /** Where the section plane is, -1 to 1 across the rocket; 0 is its centre line. Not kept between launches. */
  sectionAt: number;
  showInternals: boolean;
  shadows: boolean;
  /** Night lights the rocket by its own parts. Like `brightness`, kept neither in the model nor between launches. */
  look: Look;
  /** How bright those parts are drawn at Night, 0 to 1. */
  brightness: number;
  units: Units;
  /** The Parts tab is shown (the window's setting of that name, on as shipped). */
  partsWorkspace: boolean;
  setPartsWorkspace(on: boolean): void;
  /** Component ids hidden with the tree eye toggle. */
  hidden: string[];
  /**
   * The open Compare view (M2.7): Old and New versions (`step:N`, `rev:NN`,
   * `run:<id>`, `live`), or null when closed.
   */
  compare: CompareSelection | null;
  /**
   * The history step the page is showing (page 02: the step whose change the
   * selected part's proposal shows), or null. The history strip marks it as
   * current when no step is selected, so strip, viewport, Changed fields
   * card, and thread agree (BC5).
   */
  focusStep: number | null;
  /** The open part dialog (rename, delete confirmation, or a failed part operation), or null. */
  partDialog: PartDialog | null;
  /** What writes said of files that were replaced or left as another program wrote them, until the window has told the person. */
  fileNotes: readonly string[];
  /** The person was told. */
  toldFileNotes(): void;
  /** A page change is waiting on the person: what could not be saved. */
  leaving: { problems: readonly string[] } | null;
  /** The answer to `leaving`: true drops what could not be saved and changes page. */
  answerLeave(leave: boolean): void;
  /** Changes page once what the page holds is saved, or the person chose to drop it. The change is immediate when nothing is unsaved. */
  navigate(page: PageId, tab?: string): void;
  /** `navigate`, for a caller that goes on to act on the new page. */
  goToPage(page: PageId, tab?: string): Promise<void>;
  /** `animate` eases the explode change (M3.2) instead of jumping. */
  setView(v: { view?: ViewId; explode?: number; animate?: boolean; section?: boolean; sectionAt?: number; showInternals?: boolean; shadows?: boolean; look?: Look; brightness?: number }): void;
  /** Sets the toolbar's unit locally; what the project's own `[display_units]` drives. */
  setUnits(units: Units): void;
  /** The Units control (R3.4): writes the project's `[display_units]`, which does not change the model hash. Never rejects: a failure reverts and shows the error dialog. */
  setProjectUnits(units: Units): Promise<void>;
  toggleHidden(id: string): void;
  /** Opens (or retargets) the Compare view; null closes it. */
  setCompare(sel: CompareSelection | null): void;
  setFocusStep(seq: number | null): void;
  setPartDialog(dialog: PartDialog | null): void;
  /** What the Assembly tab's Placement panel is on, or null while it is closed: the tree, the inspector and the part menus all open it. */
  placing: Placing | null;
  setPlacing(placing: Placing | null): void;
  /** Opens the Placement panel on another part, once what is unsaved on the page is saved or given up. */
  place(placing: Placing): Promise<void>;
  /** The last placement that was written, and the flight numbers from before it, for the status line. */
  placed: Placed | null;
  setPlaced(placed: Placed | null): void;
}

/** A custom part of the rocket to be moved, or one of the project's documents to be put in. */
export type Placing = { id: string } | { document: string };

export interface FlightNumbers {
  mass: number;
  cg: number;
  stability: number;
}

export interface Placed {
  /** The model it made: the change is that model's, and no later one's. */
  modelHash: string;
  before: FlightNumbers;
}

/** Held in the store because the tree, the inspector and the Delete key all open the same dialogs. */
export type PartDialog = { kind: "rename"; id: string } | { kind: "delete"; id: string; also?: readonly string[] } | { kind: "error"; title: string; message: string };

/** Old and New of the Compare view. */
export interface CompareSelection {
  old: string;
  new: string;
}

/**
 * The agent pane's state on the app side (B12): the embedded Lecturn chat
 * runs in the guest, so the app keeps only the project's Lecturn threads for
 * the rail and the one the embed shows. (B17 removed the old chat's threads,
 * timelines and approvals.)
 */
export interface ChatSlice {
  lecturn: LecturnThreads;
  /** Whether the Lecturn embed is mounted as the pane (the rail then lists `lecturn.threads`). */
  setEmbedded(on: boolean): void;
  /** The thread the embed shows now (the guest's `thread.changed`/`ready`, or a rail click). */
  setLecturnThread(threadId: string | null): void;
  /**
   * Asks the app server for a new thread (`embed.createThread`) and records
   * how that went in `lecturn.threadStart`. Resolves its id, or null when one
   * is already being made or it failed (the reason is on screen, not thrown).
   */
  createThread(input: { title: string; appData: string }): Promise<string | null>;
}

/** A new thread on its way: what the rail and the empty pane's prompt show meanwhile, and why it did not arrive. */
export type ThreadStart = { state: "idle" } | { state: "starting" } | { state: "error"; message: string };

/**
 * The project's Lecturn threads (B12; `embed.threads` pushes) and the one the
 * embed shows. `activeKey` is that thread's rail key (`embed/threads.ts`
 * `railKey`): it keeps the rail selection through a live switch (D25), while
 * the new server's list has not arrived yet.
 */
export interface LecturnThreads {
  embedded: boolean;
  /** Null until the first push (or without Lecturn). */
  threads: EmbedThread[] | null;
  activeThreadId: string | null;
  activeKey: string | null;
  threadStart: ThreadStart;
}

/**
 * Series colours for the Results overlay, in slot order: A teal, B sand (C §2),
 * then four more for R3.5's six runs. Every pair stays at least 8.5 OKLab dE
 * apart under protan, deutan and tritan simulation, each new colour at 3:1 or
 * better on the page background; the plot's legend names each run, so identity
 * never rests on colour alone.
 * Mirrors `--rw-series-*` in tokens.css.
 */
export const SERIES_COLORS = ["#61b5ad", "#f1ae6e", "#3a6bb8", "#9f75e1", "#b83d6d", "#38a017"] as const;

/** The overlay's slots, one per colour, in order (`data-series` on rows, dots and legend swatches). */
export const SERIES_SLOTS = ["a", "b", "c", "d", "e", "f"] as const;

export type SeriesSlot = (typeof SERIES_SLOTS)[number];

export interface RunsSlice {
  /** Row keys overlaid on the plots, at most six (`SERIES_SLOTS`), oldest pick first. */
  overlay: string[];
  /** Last `sim.run` answer per sim. */
  started: Record<string, SimulateOut>;
  error: string | null;
  run(sim: string, opts?: { force?: boolean }): Promise<SimulateOut>;
  cancel(jobId: string): Promise<JobInfo>;
  /** Clears `error`, once it has been read. */
  dismissError(): void;
  /** Removes one stored run (`run.delete`) and drops it from the plot overlay and the selection. */
  deleteRun(target: { key: string; sim: string; runId: string }): Promise<void>;
  /** Overlay a run row by its key (`rowKey`: the sim id, or `<sim>@<run id>` for a superseded run). */
  toggleOverlay(key: string): void;
}

export interface AppState {
  project: ProjectSlice;
  draft: DraftSlice;
  selection: SelectionSlice;
  ui: UiSlice;
  chat: ChatSlice;
  runs: RunsSlice;
  thumbs: ThumbsSlice;
  fabricate: FabricateSlice;
  parts: PartsSlice;
}

/** Why the session did not take a change to a custom part. */
export interface PartProblem {
  title: string;
  messages: readonly string[];
  /** What to do about it. */
  hint: string | null;
  /** The change can be made all the same, leaving features in error. */
  force?: { title: string; ops: readonly Record<string, unknown>[]; label: string; part: string } | undefined;
}

/** A shape of the open part that is not the saved one: rolled back, or with a change that is being tried. */
export interface PartShape {
  /** The feature it is the state after; `""` before the first, null for the whole part. */
  after: string | null;
  revision: string;
  meshes: DeepReadonly<schema.PartMesh[]>;
  bodies: number;
}

/** A feature being made or changed (`slices/partFeatures.ts`). Nothing of it is saved. */
export interface FeatureDialog {
  part: string;
  kind: string;
  form: FeatureForm;
  /** The revision of the part it was opened on, or last brought up to. */
  on: string;
  /** The part was changed since by somebody else, or by an undo: nothing is tried or written until the person says what to do with it. */
  stale: boolean;
  /** The feature it changes; null for a new one. */
  feature: string | null;
  name: string;
  /** The feature's fields as they are saved. */
  was: Values;
  values: Values;
  /** The field of references that what is picked goes into. */
  active: string | null;
  /** The view shows the result, not the part as it was before. */
  preview: boolean;
  /** The part before the feature: what is picked is picked on this. */
  base: PartShape | null;
  /** The part with it; null while it does not build. */
  result: PartShape | null;
  /** While it does not build: the part with the sizes changed that the session says would build. */
  would: (PartShape & Fix) | null;
  /** The feature's id in `result`, or in `would`. */
  made: string | null;
  asking: boolean;
  /** Why it does not build. */
  said: { text: string; fix: Fix | null; past?: boolean; lost: DeepReadonly<schema.PartLostReference[]>; message?: string | null; hint?: string | null } | null;
  /** The same, of one field. */
  wrong: Readonly<Record<string, string>>;
  /** It was accepted and not written: `would` lists the later features it breaks, each with its reason. */
  refused: { would: readonly string[]; force: boolean } | null;
  /** It was accepted while something was missing. */
  pressed?: boolean;
  /** It is on its way to be written: until the answer it is neither changed nor closed, and it can be left for another part. */
  saving?: boolean;
}

/** A dialog that was left open on a part when another came on screen. */
export interface PartDraft {
  dialog: FeatureDialog;
  /** Where the rollback bar stood: a new feature goes in there. */
  bar: string | null;
}

/** A sketch that is open for drawing (`slices/partSketch.ts`). Nothing of it is saved. */
export interface SketchMode {
  part: string;
  /** The sketch it changes; null for a new one. */
  feature: string | null;
  name: string;
  /** The revision of the part it was opened on, or last brought up to. */
  on: string;
  /** The part was changed since by somebody else. The drawing waits until the person says what to do with it. */
  stale: boolean;
  /** The drawing; null while a new sketch still wants its plane. */
  fields: SketchFields | null;
  /** The sketch as it is saved. */
  was: SketchFields | null;
  /** What the solver says of `fields`; null until it has. */
  solved: Solved | null;
  /** The outlines of texts, splines and projected edges in the last drawing that solved. */
  drawn: Solved["drawn"];
  asking: boolean;
  /** A tool of the worker's is at it. */
  working: boolean;
  /** It is on its way into the part, and takes no change until it is there or is refused. */
  saving: boolean;
  /** Why the last thing asked for could not be done. */
  error: { text: string; hint: string | null } | null;
  /** What a tool could not keep. */
  notes: readonly string[];
  /** The drawings before this one, and those that were undone. */
  past: readonly SketchFields[];
  future: readonly SketchFields[];
  /** The part before the sketch. */
  base: PartShape | null;
  /** Its axes in the part's; null until the session has said them. */
  frame: DeepReadonly<schema.PartSketchFrame> | null;
  /** Why they cannot be worked out. */
  apart: string | null;
  /** It was confirmed and not written: the later features it breaks, each with its reason. */
  refused: { would: readonly string[]; force: boolean } | null;
}

/** Where a drag has things. */
export interface DragFrame {
  fields: SketchFields;
  solved: Pick<Solved, "points" | "radii" | "drawn" | "turned" | "driven">;
}

/** Sketch mode (`slices/partSketch.ts`). */
export interface PartSketching {
  sketch: SketchMode | null;
  /** Sketches left open on parts that are not on screen, by the part's id. */
  sketches: Readonly<Record<string, SketchMode>>;
  /** The sketch that was just cancelled, to be brought back. */
  cancelled: SketchMode | null;
  /** Starts a sketch on a plane, or on what is picked, or asks for one. */
  newSketch(on?: Ref): void;
  editSketch(id: string): void;
  /** Opens a sketch's dialog, for the plane it lies on. */
  editPlane(id: string): Promise<void>;
  /** The plane or mate frame that was chosen in the list, for a sketch that wants one. */
  pickPlane(id: string | null): void;
  /** Gives the sketch its plane, or another. */
  sketchOn(on: Ref): void;
  /** Takes a change of the drawing. Of `inferred` constraints, one that says what is so without it goes again. */
  draw(fields: SketchFields, inferred?: readonly string[]): Promise<void>;
  /** How the drawing would stand with a change, without making it. */
  tryDraw(fields: SketchFields): Promise<Solved | { why: string }>;
  /** How a sketch of the open part stands as it is saved, and where it lies; null when that cannot be told. */
  solvedSketch(id: string): Promise<schema.PartSketchOut | null>;
  /** What an edge, a corner or a flat face looks like on the open sketch's plane, as `j1`; or why nothing of it is seen there. */
  outlineOf(from: Ref): Promise<Solved | { why: string }>;
  /** What of a component of the rocket the open sketch can take, as it would be there; or why that cannot be told. */
  outlinesOf(component: string): Promise<schema.ComponentOutlinesOut | { why: string }>;
  /** A tool of the worker's (`part.help sketch_tool`): false, with the reason in `error`, when it cannot be done. */
  applyTool(tool: Readonly<Record<string, unknown>>): Promise<boolean>;
  /** Moves what the pointer holds. Null lets go of it where it is, and only then is the drawing another. */
  drag(held: { of: string; from: P2; to: P2 } | null): Promise<void>;
  /** Hears each frame of a drag as it arrives, and null when it is over. None of them goes through the state: a render of the page for each is more than a frame has time for. */
  watchDrag(fn: (frame: DragFrame | null) => void): () => void;
  /** One change of the drawing back, or forward; false when there is none. */
  undoDraw(): boolean;
  redoDraw(): boolean;
  /** Writes the drawing as one step. */
  confirmSketch(force?: boolean): Promise<boolean>;
  cancelSketch(): void;
  /** Brings back the one that was cancelled. */
  restoreSketch(): void;
  dismissCancelled(): void;
  /** Does what the person drew on the sketch as it is now. */
  reapplySketch(): void;
  clearSketchError(): void;
}

/** The features of the open part (`slices/partFeatures.ts`). */
export interface PartFeatures {
  /** The feature the rollback bar stands after: `""` before the first, null at the end. */
  bar: string | null;
  /** The part as it stood at the bar; null at the end, and until it is known. */
  rolled: PartShape | null;
  rolling: boolean;
  dialog: FeatureDialog | null;
  /** Unsaved features of the parts that are not on screen, by the part's id. They are back when it is. */
  drafts: Readonly<Record<string, PartDraft>>;
  /** The kinds of feature the document takes; null until asked. */
  kinds: DeepReadonly<schema.PartHelpTopic[]> | null;
  readKinds(): Promise<void>;
  /** Moves the bar. A view: nothing is written. */
  rollTo(after: string | null): void;
  /** Opens a feature's dialog with its values; a sketch for drawing. */
  editFeature(id: string): Promise<void>;
  /** Opens the dialog of a new feature at the bar, with what is picked in its fields. */
  newFeature(kind: string, picks?: readonly Topo[], chosen?: string | null): Promise<void>;
  setField(key: string, value: unknown): void;
  /** Several that belong together, tried once. */
  setFields(values: Readonly<Record<string, unknown>>): void;
  setActive(key: string | null): void;
  setPreview(on: boolean): void;
  /** Puts references into the active field; false when none of them fits it. */
  giveRefs(refs: readonly Ref[], toggle: boolean): boolean;
  giveTopo(what: readonly Topo[], toggle: boolean): boolean;
  giveFeature(id: string): boolean;
  /** Writes it as one step. False, with the reason in the dialog, when it was refused. */
  acceptDialog(force?: boolean): Promise<boolean>;
  closeDialog(): void;
  /** Brings a stale dialog up to the part as it is now, and tries it on that. */
  reapplyDialog(): void;
  /** Tells the session which parts there are unsaved features on, so that an agent that edits one is told. */
  tellDrafts(): Promise<void>;
  /** One edit of the open part as one step of the history; `force` writes it even if it breaks features. */
  change(title: string, ops: readonly Record<string, unknown>[], label: string, force?: boolean): Promise<boolean>;
  /** Makes the change `problem` tells of all the same, on the part it was refused of; false when that is not the one on screen. */
  changeAnyway(): Promise<boolean>;
  /** `after` is a feature's id, or `""` for the start. */
  moveFeature(id: string, after: string): Promise<boolean>;
  suppressFeature(id: string, off: boolean): Promise<boolean>;
  renameFeature(id: string, name: string): Promise<boolean>;
  deleteFeature(id: string): Promise<boolean>;
  /** Colours faces or bodies; null takes the colour away. */
  setLook(on: readonly Topo[], color: string | null): Promise<boolean>;
}

/** Which feature made each named face of one revision of a part. */
export interface PartMakers {
  part: string;
  revision: string;
  /** A feature's id by the face's name. */
  of: Readonly<Record<string, string>>;
}

/** The Parts page's documents (`slices/parts.ts`). */
export interface PartsSlice extends PartFeatures, PartSketching {
  /** The project's custom parts; null until they are read. */
  list: DeepReadonly<schema.PartEntry[]> | null;
  /** The STEP files of other programs that parts can be made with. */
  bodies: DeepReadonly<schema.PartBodyFile[]>;
  listError: string | null;
  /** The part on screen, by id. */
  open: string | null;
  /** Its document as last read; null while it is on its way. */
  doc: DeepReadonly<schema.PartGetOut> | null;
  docError: string | null;
  /** The feature chosen in the list, by id. */
  feature: string | null;
  /** What is picked on the part, in the order it was picked. Picks and the chosen feature take turns: one clears the other. */
  picks: readonly Topo[];
  /** Null until the session has said; the faces' labels tell most of it before that. */
  makers: PartMakers | null;
  /** A change is on its way to the session. */
  busy: boolean;
  problem: PartProblem | null;
  /** What steps of the history did to parts, as the page saw it, by step (`step:4`): `pages/parts/coedit.ts`. */
  seen: SeenSteps;
  /** The numbers those steps changed, where the page saw the part before and after. */
  sizes: SeenSizes;
  /** Reads the list and the open document again. */
  refresh(): Promise<void>;
  /** Reads the list alone, for a page that has no part open. */
  readList(): Promise<void>;
  show(id: string): void;
  selectFeature(id: string | null): void;
  /** Picks it, or lets it go when it is picked. While a dialog is open this and the next go to its active field. */
  pick(what: Topo): void;
  setPicks(what: readonly Topo[]): void;
  /** Lets go of every pick and of the chosen feature. */
  clearSelection(): void;
  /** Has the session look at the files of a part's meshes, and make a damaged one again. */
  remakeMeshes(id: string): Promise<void>;
  /** Makes the shape of a part that was built on another computer here; false when it could not be, and `problem` says why. */
  buildHere(id: string): Promise<boolean>;
  /** Takes what this CAD version makes of a part another one worked out. */
  acceptRebuilt(id: string): Promise<boolean>;
  /** Brings a STEP file of another program into the project as the body `id`; `replace` puts it in the place of the one that has that id. */
  importBody(path: string, id: string, replace?: boolean): Promise<schema.PartImportBodyOut | { error: string }>;
  /** The session's measurement, or why there is none. Nothing is written. */
  measure(id: string, what: Omit<schema.PartMeasureIn, "part">): Promise<schema.PartMeasureOut | { error: string }>;
  dismissProblem(): void;
  /** Says over the view that a change of a part was not made ("width was not set to 60 mm"), where the row it was typed in is gone. */
  sayNotTaken(id: string, what: string, why: string): void;
  /** Each of these is one step of the history; false when it was refused, and `problem` says why. */
  create(name: string): Promise<boolean>;
  duplicate(id: string): Promise<boolean>;
  rename(id: string, name: string): Promise<boolean>;
  remove(id: string): Promise<boolean>;
  /** Null once written, else why the value was not taken. */
  setParam(id: string, name: string, value: string): Promise<string | null>;
  /** One the part has not. `kind` is what it measures, which a plain number does not say. */
  addParam(id: string, name: string, value: string | number, kind: string): Promise<string | null>;
  /** One that something uses stays, and the answer says what. */
  deleteParam(id: string, name: string): Promise<string | null>;
}

/** The Fabricate tab's Export parts panel (R7.4, `slices/fabricate.ts`). */
export interface FabricateSlice {
  /** The page Fabricate returns to (close, Cancel, the approval badge); null until it first opens. Never Fabricate itself. */
  previous: PageId | null;
  /** Component ids the panel exports (its chips), in the order chosen; empty while it exports a custom part. */
  components: string[];
  /** The custom part it exports, by its document's id. The engine writes a custom part by itself, so never with components. */
  part: string | null;
  /** The component whose values of that part the file has; null for those of the part's document. */
  at: string | null;
  /** Components picked with these that cannot go in the same export. */
  leftOut: string[];
  /** Fabricate became the page, from `from`: keeps `from` to go back to, and takes the tree's selected parts as the chips when there are any; from Parts, the open part. */
  enter(from: PageId): void;
  /** A component that places a custom part stands for that part. */
  setComponents(ids: readonly string[]): void;
  setPart(part: string | null, at?: string | null): void;
  /** The panel's options; null fields take the sidecar's defaults (`pages/fabricate/model.ts`). */
  panel: PanelOptions;
  setPanel(patch: Partial<PanelOptions>): void;
  /** The centre's view: the Files table, or the 3D preview (an outline for DXF and SVG). */
  view: FabricateView;
  setView(view: FabricateView): void;
  /** The latest dry run of the panel's request (R7.4: everything shown before writing comes from it). */
  dry: DryState;
  setDry(dry: DryState): void;
  /** An export is being written. */
  exporting: boolean;
  /** The last save dialog was cancelled; cleared by the next change. */
  cancelled: boolean;
  /** What the last export wrote (mockup 09), until Export again…, Done, or a new selection. */
  result: FabricateResult | null;
  /** The export started (`exporting`), ended with `result`, or was cancelled (`result` null). */
  exportStarted(): void;
  exportEnded(result: FabricateResult | null, cancelled: boolean): void;
  /** Export again…: back to the panel's options. */
  clearResult(): void;
  /**
   * Why the last write wrote nothing although the person chose where: the
   * design changed after the dry run it was bound to (finding A3). Shown
   * over the fresh dry run until the next export or change.
   */
  conflict: string | null;
  /** Bumped by `exportConflict`: the dry run is asked again even for the same request and model. */
  redo: number;
  /** A write came back `conflict`: nothing was written; say so and ask the dry run again. */
  exportConflict(message: string): void;
}

export type FabricateView = "files" | "preview";

/** One part export as written. */
export interface FabricateResult {
  out: DeepReadonly<schema.ExportOut>;
  /** Absolute paths main wrote (the desktop); null where the host cannot say (a browser). */
  written: readonly string[] | null;
  /** The selection in words, as the panel had it (`Body tube and children`). */
  subject: string;
  format: PartFormat;
}

/** Rendered part thumbnails of the committed model (M3.6). */
export interface ThumbsSlice {
  /** `model_hash` the thumbnails belong to. */
  hash: string | null;
  /** `thumbKey(id, variant)` -> PNG data URL. */
  urls: Record<string, string>;
  /** Keys this window rendered (the rest came from the cache). */
  rendered: string[];
  /** Switches to `hash` and reads its cached thumbnails (`thumb.get`). */
  load(hash: string): Promise<void>;
  /** Adds a rendered thumbnail and stores it in the cache (`thumb.put`). */
  add(hash: string, key: string, pngBase64: string): Promise<void>;
}

export type SliceKey = keyof AppState;

/** Shared by the slice creators: store access plus the live connection. */
export interface SliceCtx {
  get(): AppState;
  /** Shallow-merges `partial` into slice `key`. */
  patch<K extends SliceKey>(key: K, partial: Partial<AppState[K]> | ((s: AppState[K]) => Partial<AppState[K]>)): void;
  /** The connected client and project, or throws. */
  conn(): { client: RpcLike; projectId: string };
  client: RpcLike | null;
  projectId: string | null;
  /** The loaded wasm core (kept across mismatches so a sidecar restart can re-handshake). */
  core: PreviewCore | null;
  loadCore: () => Promise<PreviewCore>;
  now(): number;
  /** Disposers for the current connection's listeners. */
  cleanup: (() => void)[];
  /** A draft commit is on its way, so a mirror change may be that commit and not another writer. */
  draftWriting: boolean;
  /** The hash the last write produced, until the mirror reaches it. `from` is the mirror when it landed; `through` the writes before it whose pushes come first. */
  landed: { from: string | null; to: string; through: string[] } | null;
  /** The last step a write answered with. */
  landedStep: number | null;
}
