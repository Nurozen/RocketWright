/**
 * `fabricate` (R7.4): what the Fabricate tab's Export parts panel works on,
 * held in the store because the tab, the tree menu, the inspector and File >
 * Export parts… all open it. The panel covers the agent pane while Fabricate
 * is the page, so the page it was opened from is kept: close, Cancel and the
 * approval badge go back there (deviation 19).
 */
import type { PageId } from "@rw/contracts";
import type { FabricateSlice, SliceCtx } from "../types.ts";
import { selectedComponentIds } from "./selection.ts";

/** Pages whose panel covers the agent pane: the chat is a snapshot, and Undo, Redo and Delete are off (deviation 19). */
export const COVERS_CHAT: ReadonlySet<PageId> = new Set<PageId>(["fabricate"]);

/** The page's panel covers the agent pane. */
export function chatCovered(s: { ui: { page: PageId } }): boolean {
  return COVERS_CHAT.has(s.ui.page);
}

export function createFabricateSlice(ctx: SliceCtx): FabricateSlice {
  return {
    previous: null,
    components: [],
    enter(from: PageId): void {
      // The panel's chips start from the tree selection; with nothing selected they keep the last choice.
      const picked = selectedComponentIds(ctx.get().selection.refs);
      ctx.patch("fabricate", {
        ...(COVERS_CHAT.has(from) ? {} : { previous: from }),
        ...(picked.length > 0 ? { components: picked } : {}),
      });
    },
    setComponents(ids: readonly string[]): void {
      ctx.patch("fabricate", { components: [...new Set(ids)] });
    },
  };
}
