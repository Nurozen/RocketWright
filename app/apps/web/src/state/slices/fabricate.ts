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
import { choiceOf, type ExportChoice } from "../../pages/fabricate/customPart.ts";
import { DEFAULT_PANEL, IDLE_DRY, type PanelOptions, type PartFormat } from "../../pages/fabricate/model.ts";
import type { FabricateSlice, SliceCtx } from "../types.ts";
import { selectedComponentIds } from "./selection.ts";

/** Pages whose panel covers the agent pane: the chat is a snapshot, and Undo, Redo and Delete are off (deviation 19). */
export const COVERS_CHAT: ReadonlySet<PageId> = new Set<PageId>(["fabricate"]);

/** The page's panel covers the agent pane. */
export function chatCovered(s: { ui: { page: PageId } }): boolean {
  return COVERS_CHAT.has(s.ui.page);
}

/** What one kind of export takes and the other may not: a choice of the other kind starts from STL again. */
const FLAT: readonly PartFormat[] = ["dxf", "svg"];
const OF_PARTS: readonly PartFormat[] = ["step"];

export function createFabricateSlice(ctx: SliceCtx): FabricateSlice {
  const choose = ({ components, part, at, leftOut }: ExportChoice): void => {
    ctx.patch("fabricate", (f) => {
      const lost = part !== null ? (part === f.part ? [] : FLAT) : f.part !== null ? OF_PARTS : [];
      const panel: PanelOptions = lost.includes(f.panel.format) ? { ...f.panel, format: "stl" } : f.panel;
      return { components, part, at, leftOut, panel };
    });
  };
  const fromTree = (ids: readonly string[]): ExportChoice => choiceOf(ids, ctx.get().project.snapshot?.evaluated?.components);
  return {
    previous: null,
    components: [],
    part: null,
    at: null,
    leftOut: [],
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
      const open = ctx.get().parts.open;
      // From the Parts page it is the part on screen, whatever the tree has selected.
      if (from === "parts" && open !== null) choose({ components: [], part: open, at: null, leftOut: [] });
      else if (picked.length > 0) choose(fromTree(picked));
      ctx.patch("fabricate", {
        ...(COVERS_CHAT.has(from) ? {} : { previous: from }),
        // Coming back shows the options, not the last export's result.
        result: null,
        cancelled: false,
        conflict: null,
      });
    },
    setComponents(ids: readonly string[]): void {
      choose(fromTree(ids));
      ctx.patch("fabricate", { result: null, cancelled: false, conflict: null });
    },
    setPart(part, at = null): void {
      choose({ components: [], part, at, leftOut: [] });
      ctx.patch("fabricate", { result: null, cancelled: false, conflict: null });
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
