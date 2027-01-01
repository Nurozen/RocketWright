/** What the person is doing in sketch mode: the tool in hand, what is picked, what is being drawn. The drawing itself is in the store. */
import { useSyncExternalStore } from "react";
import type { NewDimension } from "./dims.ts";
import type { Drawing, PlacedSize } from "./draw.ts";
import type { P2 } from "./model.ts";
import type { FormState, SketchTool } from "./tools.ts";

/** The field on a dimension: of one that is there (`id`), or of one that is being placed. */
export interface OpenField {
  id: string | null;
  dimension: NewDimension;
  offset: P2;
  text: string;
  why: string | null;
  /** The rest of the sketch already sets this size, so it can only show it. */
  twice: boolean;
}

/** What the forms of the polygon and of text say, as it is typed. */
export interface Wording {
  sides: string;
  text: string;
  /** `Liberation Sans`, or the path of a font of the project. */
  font: string;
  height: string;
  turn: string;
  align: "left" | "center" | "right";
  bold: boolean;
  italic: boolean;
}

export interface SketchUiState {
  tool: SketchTool;
  /** The arc and the rectangle used last: their buttons bring that one back. */
  last: Readonly<Record<string, SketchTool>>;
  /** What is drawn is construction geometry. */
  construction: boolean;
  drawing: Drawing | null;
  /** Things of the sketch, by id: what is drawn, constraints and dimensions. */
  picks: readonly string[];
  /** Every constraint's mark shows, not only those of what is under the pointer. */
  marks: boolean;
  /** Where a dimension's number was put, from the middle of what it measures (mm). The document keeps no places. */
  labels: Readonly<Record<string, P2>>;
  field: OpenField | null;
  /** The sizes of what was just drawn, that can be typed. */
  sizes: { made: readonly string[]; list: readonly PlacedSize[] } | null;
  /** Of those `sizes`, one that was typed was not taken, and says why. */
  unfit: SketchUiState["sizes"];
  form: FormState | null;
  /** What the next polygon or text is; it stays for the one after. */
  wording: Wording;
  /** Why the last click with it drew nothing. */
  wordingWhy: string | null;
  /** Lines of what could be put in the sketch, while it is only looked at (mm). */
  ghost: readonly (readonly P2[])[] | null;
  /** The outlines that do not close are marked. */
  faults: boolean;
}

export const IDLE: SketchUiState = { tool: "select", last: {}, construction: false, drawing: null, picks: [], marks: false, labels: {}, field: null, sizes: null, unfit: null, form: null, wording: { sides: "6", text: "", font: "Liberation Sans", height: "10 mm", turn: "0 deg", align: "left", bold: false, italic: false }, wordingWhy: null, ghost: null, faults: false };

export interface SketchUi {
  get(): SketchUiState;
  set(patch: Partial<SketchUiState>): void;
  /** For another sketch: nothing in hand, and what is shown as it was. */
  reset(): void;
  subscribe(fn: () => void): () => void;
}

export function createSketchUi(): SketchUi {
  let state = IDLE;
  const listeners = new Set<() => void>();
  const set = (patch: Partial<SketchUiState>): void => {
    state = { ...state, ...patch };
    for (const fn of listeners) fn();
  };
  return {
    get: () => state,
    set,
    reset: () => set({ ...IDLE, marks: state.marks, last: state.last, wording: state.wording }),
    subscribe(fn) {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
  };
}

export const useSketchUi = (ui: SketchUi): SketchUiState => useSyncExternalStore(ui.subscribe, ui.get, ui.get);
