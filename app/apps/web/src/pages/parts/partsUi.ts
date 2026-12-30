/**
 * How the Parts view looks at a part: the direction, the section plane and
 * whether the panels beside it are folded away. Presentation only, so it
 * lives beside the page, as the Fabricate previews' does.
 */
import { useMemo, useSyncExternalStore } from "react";
import type { ViewPose } from "../../viewport/views.ts";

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
    iso: [0.62, 0.62, 0.86],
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

export interface PartsUiState {
  view: StandardView;
  /** A new object each time a view is asked for, so asking again comes back to it after an orbit. */
  pose: ViewPose;
  section: SectionState;
  /** The person folded the panels, or unfolded them; null follows the window's width. */
  folded: boolean | null;
}

export const DEFAULT_SECTION: SectionState = { on: false, axis: "y", at: null, flip: false };

export interface PartsUi {
  get(): PartsUiState;
  look(view: StandardView): void;
  setSection(patch: Partial<SectionState>): void;
  fold(folded: boolean | null): void;
  subscribe(fn: () => void): () => void;
}

export function createPartsUi(): PartsUi {
  let state: PartsUiState = { view: "iso", pose: standardPose("iso"), section: DEFAULT_SECTION, folded: null };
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
    subscribe(fn) {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
  };
}

export function usePartsUi(ui: PartsUi): PartsUiState {
  return useSyncExternalStore(ui.subscribe, ui.get, ui.get);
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
