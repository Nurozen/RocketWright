/**
 * How the Parts view looks at a part: the direction, the section plane, what
 * the pointer is over and may pick, and whether the panels beside it are
 * folded away. Presentation only, so it
 * lives beside the page, as the Fabricate previews' does.
 */
import type { PartMeshFile } from "@rw/contracts";
import { useMemo, useSyncExternalStore } from "react";
import type { Hit, PickFilter } from "../../viewport/topoPick.ts";
import type { ViewPose } from "../../viewport/views.ts";
import type { Tight } from "./topoWords.ts";
import { createSketchUi, type SketchUi } from "./sketch/sketchUi.ts";

export type SectionAxis = "x" | "y" | "z";

export interface SectionState {
  on: boolean;
  /** The plane is square to this axis of the part. */
  axis: SectionAxis;
  /** Along that axis (mm, the part's own coordinates); null puts it in the middle. */
  at: number | null;
  /** Cut away the other half. */
  flip: boolean;
}

/** The directions a part is looked at from, named for the side that faces the viewer. */
export type StandardView = "iso" | "front" | "back" | "left" | "right" | "top" | "bottom";

export const STANDARD_VIEWS: readonly { id: StandardView; label: string }[] = [
  { id: "iso", label: "Isometric" },
  { id: "front", label: "Front" },
  { id: "back", label: "Back" },
  { id: "left", label: "Left" },
  { id: "right", label: "Right" },
  { id: "top", label: "Top" },
  { id: "bottom", label: "Bottom" },
];

const FOV_DEG = 24;
/** Straight up and down leave the turn about the axis open; this much of a lean settles it: -Y at the bottom of the screen in Top. */
const LEAN = 1e-4;

/**
 * Where the camera stands for each view (Y-up world: the part's x, y, z are
 * the world's x, -z, y). Front looks along +Y with X to the right, as the
 * view cube is labelled.
 */
export function standardPose(view: StandardView): ViewPose {
  const dir: Record<StandardView, [number, number, number]> = {
    iso: [0.7, 0.84, 0.76],
    front: [0, 0, 1],
    back: [0, 0, -1],
    left: [-1, 0, 0],
    right: [1, 0, 0],
    top: [0, 1, LEAN],
    bottom: [0, -1, LEAN],
  };
  const [x, y, z] = dir[view];
  const l = Math.hypot(x, y, z);
  return { dir: [x / l, y / l, z / l], up: [0, 1, 0], fovDeg: FOV_DEG };
}

/** What the pointer, or the keyboard, is at: everything there, nearest first, and which of it is meant. */
export interface Hover {
  stack: readonly Hit[];
  at: number;
  /** Where on the view (CSS pixels). */
  x: number;
  y: number;
  /** The arrow keys came here, so Enter picks it. */
  keyed?: boolean;
}

export const PICK_FILTERS: readonly { id: PickFilter; label: string }[] = [
  { id: "any", label: "Anything" },
  { id: "face", label: "Faces" },
  { id: "edge", label: "Edges" },
  { id: "vertex", label: "Corners" },
  { id: "body", label: "Bodies" },
];

export interface Naming {
  of(kind: string, name: string): string | null;
  /** The edge at a point of the part (mm), by its lasting name. */
  edgeAt(at: readonly [number, number, number]): string | null;
  /** The narrowest face beside that edge, which is what a size there runs out of. */
  tightAt(at: readonly [number, number, number]): Tight | null;
}

export interface Whole {
  part: string;
  bodies: readonly { body: string; mesh: PartMeshFile }[];
  /** The feature that made a face, by its number. */
  makerOf: (body: string, face: number) => string | null;
}

export interface PartsUiState {
  view: StandardView;
  /** A new object each time a view is asked for, so asking again comes back to it after an orbit. */
  pose: ViewPose;
  section: SectionState;
  /** The person folded the panels, or unfolded them; null follows the window's width. */
  folded: boolean | null;
  /** What can be picked. */
  filter: PickFilter;
  /** Dragging draws a selection box in place of turning the part. */
  box: boolean;
  measure: boolean;
  /** The features that made what is picked, by id: the list marks them. */
  madeBy: readonly string[];
  /** The feature that made what is under the pointer. */
  overBy: string | null;
  /** The material a part is weighed as, by the part's id: the document names none. */
  materials: Readonly<Record<string, string>>;
  /** The canvas's words for what is on it; null where there is no canvas. */
  naming: Naming | null;
  /** The part as it is saved, once it is on the canvas: what the agent's pane draws of it. */
  whole: Whole | null;
  /** Why the tool that is pointed at cannot be used. */
  why: string | null;
  /** The feature whose name is being typed over in the list. */
  renaming: string | null;
  /** The sheet of shortcuts is open. */
  sheet: boolean;
}

export const DEFAULT_SECTION: SectionState = { on: false, axis: "y", at: null, flip: false };

export interface PartsUi {
  get(): PartsUiState;
  look(view: StandardView): void;
  setSection(patch: Partial<SectionState>): void;
  fold(folded: boolean | null): void;
  /** Looks along a direction of the page's own. */
  aim(pose: ViewPose): void;
  setFilter(filter: PickFilter): void;
  setBox(on: boolean): void;
  setMeasure(open: boolean): void;
  setMadeBy(features: readonly string[]): void;
  setOverBy(feature: string | null): void;
  weighAs(part: string, material: string): void;
  setNaming(naming: PartsUiState["naming"]): void;
  setWhy(why: string | null): void;
  setWhole(whole: Whole | null): void;
  setRenaming(feature: string | null): void;
  setSheet(open: boolean): void;
  /** Of the sketch that is open. */
  sketch: SketchUi;
  /** Apart from the rest: it changes with every move of the pointer. */
  hover: { get(): Hover | null; set(hover: Hover | null): void; subscribe(fn: () => void): () => void };
  subscribe(fn: () => void): () => void;
}

export function createPartsUi(): PartsUi {
  let state: PartsUiState = { view: "iso", pose: standardPose("iso"), section: DEFAULT_SECTION, folded: null, filter: "any", box: false, measure: false, madeBy: [], overBy: null, materials: {}, naming: null, whole: null, why: null, renaming: null, sheet: false };
  let hover: Hover | null = null;
  const hovering = new Set<() => void>();
  const listeners = new Set<() => void>();
  const set = (patch: Partial<PartsUiState>): void => {
    state = { ...state, ...patch };
    for (const fn of listeners) fn();
  };
  return {
    get: () => state,
    look: (view) => set({ view, pose: standardPose(view) }),
    // Another axis starts from its own middle: a position on one says nothing about the other.
    setSection: (patch) => set({ section: { ...state.section, ...(patch.axis !== undefined && patch.axis !== state.section.axis ? { at: null } : {}), ...patch } }),
    fold: (folded) => set({ folded }),
    aim: (pose) => set({ pose }),
    setFilter: (filter) => set({ filter }),
    setBox: (box) => set({ box }),
    setMeasure: (measure) => set({ measure }),
    setMadeBy(madeBy) {
      if (madeBy.join() !== state.madeBy.join()) set({ madeBy });
    },
    setOverBy(overBy) {
      if (overBy !== state.overBy) set({ overBy });
    },
    weighAs: (part, material) => set({ materials: { ...state.materials, [part]: material } }),
    setNaming: (naming) => set({ naming }),
    setWhy: (why) => set({ why }),
    setWhole: (whole) => set({ whole }),
    setRenaming: (renaming) => set({ renaming }),
    setSheet: (sheet) => set({ sheet }),
    sketch: createSketchUi(),
    hover: {
      get: () => hover,
      set(next) {
        if (next === hover) return;
        hover = next;
        for (const fn of hovering) fn();
      },
      subscribe(fn) {
        hovering.add(fn);
        return () => hovering.delete(fn);
      },
    },
    subscribe(fn) {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
  };
}

export function usePartsUi(ui: PartsUi): PartsUiState {
  return useSyncExternalStore(ui.subscribe, ui.get, ui.get);
}

export function useHover(ui: PartsUi): Hover | null {
  return useSyncExternalStore(ui.hover.subscribe, ui.hover.get, ui.hover.get);
}

/** The camera square to a face that looks along `normal` (the part's axes). */
export function facePose(normal: readonly [number, number, number]): ViewPose {
  const [x, y, z] = [normal[0], normal[2], -normal[1]];
  // Straight down or up, as in Top and Bottom.
  const lean = Math.hypot(x, z) < 1e-3 ? LEAN : 0;
  const l = Math.hypot(x, y, z + lean);
  return { dir: [x / l, y / l, (z + lean) / l], up: [0, 1, 0], fovDeg: FOV_DEG };
}

/** Below this window width the panels start folded: the rail and the chat would leave the part a sliver. */
export const NARROW_PX = 1200;
const NARROW = `(max-width: ${NARROW_PX - 0.02}px)`;

/** The window is narrow, and stays told. */
export function useNarrow(): boolean {
  const media = useMemo(() => (typeof window.matchMedia === "function" ? window.matchMedia(NARROW) : null), []);
  return useSyncExternalStore(
    (fn) => {
      media?.addEventListener("change", fn);
      return () => media?.removeEventListener("change", fn);
    },
    () => media?.matches ?? false,
    () => false,
  );
}
