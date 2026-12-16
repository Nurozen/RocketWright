/**
 * The Fabricate previews' view controls (R7.4: the viewport's usual view
 * controls apply; deviation 20: no Explode or Show internals, Section stays).
 * Presentation only, so it lives beside the page rather than in the app
 * store: the toolbar row writes it and the 3D preview and outline read it.
 */
import { useSyncExternalStore } from "react";
import type { ViewId } from "@rw/contracts";

export interface PreviewUiState {
  view: ViewId;
  /** The printer bed under a print-placement preview. */
  bed: boolean;
  shadows: boolean;
  section: boolean;
  /** Dimension lines on the part (3D) and the outline (preview only, never in the file). */
  dimensions: boolean;
  /** The drawing sheet's millimetre grid (outline). */
  grid: boolean;
}

export const DEFAULT_PREVIEW_UI: PreviewUiState = { view: "iso", bed: true, shadows: true, section: false, dimensions: true, grid: true };

export interface PreviewUi {
  get(): PreviewUiState;
  set(patch: Partial<PreviewUiState>): void;
  subscribe(fn: () => void): () => void;
}

export function createPreviewUi(initial: PreviewUiState = DEFAULT_PREVIEW_UI): PreviewUi {
  let state = initial;
  const listeners = new Set<() => void>();
  return {
    get: () => state,
    set(patch) {
      state = { ...state, ...patch };
      for (const fn of listeners) fn();
    },
    subscribe(fn) {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
  };
}

export function usePreviewUi(ui: PreviewUi): PreviewUiState {
  return useSyncExternalStore(ui.subscribe, ui.get, ui.get);
}
