/**
 * `fabricate` (R7.4): what the Fabricate tab's Export parts panel works on,
 * held in the store because the tab, the tree menu, the inspector and File >
 * Export parts… all open it, and the centre (Files, 3D preview) and the panel
 * over the agent pane both read it. The panel covers the agent pane while
 * Fabricate is the page, so the page it was opened from is kept: close,
 * Cancel and the approval badge go back there (deviation 19).
 *
 * The dry run's answer lives here too (`dry`), set by the page's latest-wins
 * runner (`pages/fabricate/dryRun.ts`), so both halves show the same answer.
 */
import type { PageId } from "@rw/contracts";
import { DEFAULT_PANEL, IDLE_DRY } from "../../pages/fabricate/model.ts";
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
    panel: DEFAULT_PANEL,
    view: "files",
    dry: IDLE_DRY,
    exporting: false,
    cancelled: false,
    result: null,
    conflict: null,
    redo: 0,
    enter(from: PageId): void {
      // The panel's chips start from the tree selection; with nothing selected they keep the last choice.
      const picked = selectedComponentIds(ctx.get().selection.refs);
      ctx.patch("fabricate", {
        ...(COVERS_CHAT.has(from) ? {} : { previous: from }),
        ...(picked.length > 0 ? { components: picked } : {}),
        // Coming back shows the options, not the last export's result.
        result: null,
        cancelled: false,
        conflict: null,
      });
    },
    setComponents(ids: readonly string[]): void {
      ctx.patch("fabricate", { components: [...new Set(ids)], result: null, cancelled: false, conflict: null });
    },
    setPanel(patch): void {
      ctx.patch("fabricate", (f) => ({ panel: { ...f.panel, ...patch }, cancelled: false, conflict: null }));
    },
    setView(view): void {
      ctx.patch("fabricate", { view });
    },
    setDry(dry): void {
      ctx.patch("fabricate", { dry });
    },
    exportStarted(): void {
      ctx.patch("fabricate", { exporting: true, cancelled: false, conflict: null });
    },
    exportEnded(result, cancelled): void {
      ctx.patch("fabricate", { exporting: false, result, cancelled: result === null && cancelled });
    },
    clearResult(): void {
      ctx.patch("fabricate", { result: null, cancelled: false });
    },
    exportConflict(message: string): void {
      // The answer on screen named what was refused: it is worked out again (`fabricateDryRun.ts` reads `redo`), and the button waits for it.
      ctx.patch("fabricate", (f) => ({ exporting: false, result: null, cancelled: false, conflict: message, redo: f.redo + 1, dry: { ...f.dry, status: "computing" as const, error: null, key: null } }));
    },
  };
}
