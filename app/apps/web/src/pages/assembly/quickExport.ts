/**
 * The tree menu's Quick export (R7.4, mockup 10) as data: the flyout's
 * request for one part and the words it shows, all read from the dry run's
 * `ExportOut` (R6.1). Everything the flyout does not offer takes the
 * sidecar's defaults; Options… carries what it does offer to Fabricate.
 */
import { PART_EXPORT_FORMATS, type ExportPartOptions, type schema } from "@rw/contracts";
import type { AppStore } from "../../state/store.ts";
import type { DeepReadonly } from "../../state/types.ts";
import { DEFAULT_PANEL, fmtMm, fmtSize, fmtVolume, formatDescription, isFlatFile, ofPart, partRequest, partSettings, type ExportOut, type PartFormat } from "../fabricate/model.ts";

/** What the flyout lets a person set. Null instances: the sidecar's default. */
export interface QuickChoice {
  format: PartFormat;
  instances: schema.ExportInstances | null;
}

export const QUICK_DEFAULT: QuickChoice = { format: "stl", instances: null };

/** The flyout's `export_file` request for the component: the choice, defaults for the rest. `part` is the custom part it places, when it places one; `own`, that it gives the part values of its own, which the file then has. */
export function quickRequest(id: string, choice: QuickChoice, part: string | null = null, own = false): ExportPartOptions & { format: PartFormat } {
  return partRequest([id], { ...DEFAULT_PANEL, format: choice.format, instances: choice.instances }, part, own ? id : null) as ExportPartOptions & { format: PartFormat };
}

/** R7.4's format names: `EXPORT_FILE_TYPES` labels, the same words Fabricate's cards use. */
export const QUICK_FORMAT_DESCRIPTION: Record<PartFormat, string> = Object.fromEntries(
  PART_EXPORT_FORMATS.map(({ format }) => [format, formatDescription(format)]),
) as Record<PartFormat, string>;

export const QUICK_FORMATS: readonly { format: PartFormat; label: string }[] = PART_EXPORT_FORMATS;

/** How many instances the model gives the part (a fin set's fins); 1 for a part placed once, and for a custom part, whose file holds it once however often it is placed. */
export function instanceCount(component: DeepReadonly<schema.EvalComponent> | undefined): number {
  if (component?.shape.type === "part") return 1;
  return Math.max(1, component?.instances?.length ?? 0);
}

/**
 * The lines under the part's name: its size, then its volume
 * (`100 × 84 × 3 mm`, `17,520.0 mm³ each`) when every solid is alike, one
 * solid's size and volume when there is one, and a count, then the total
 * volume, when they differ. Two lines, so no separator is left hanging where
 * one phrase wraps. Null before an answer.
 */
export function quickSummary(out: ExportOut | null): readonly [string, string] | null {
  const solids = out?.solids ?? [];
  const first = solids[0];
  if (out === null || first === undefined) return null;
  const flat = isFlatFile(out.path);
  const size = (s: typeof first) => fmtSize(flat ? s.size_mm.slice(0, 2) : s.size_mm);
  const volume = `${fmtVolume(first.volume_mm3)} mm³`;
  if (solids.length === 1) return [`${size(first)} mm`, volume];
  const alike = solids.every((s) => size(s) === size(first) && fmtVolume(s.volume_mm3) === fmtVolume(first.volume_mm3));
  if (alike) return [`${size(first)} mm`, `${volume} each`];
  const total = solids.reduce((v, s) => v + s.volume_mm3, 0);
  return [`${solids.length} solids`, `${fmtVolume(total)} mm³ in all`];
}

/** The defaults the export will use, in words: `Print orientation · Tolerance 0.01 mm`. */
export function quickSettings(out: ExportOut | null): string | null {
  const o = out?.options;
  if (out === null || o === null || o === undefined) return null;
  if (ofPart(out)) return partSettings(out);
  return `${o.placement === "print" ? "Print orientation" : "Design position"} · Tolerance ${fmtMm(o.tolerance_mm)} mm`;
}

/**
 * Export part…: Fabricate with just this part chosen. Entering Fabricate
 * picks the tree selection, so the part is set once the page has changed
 * (and not at all when the person stayed to keep unsaved typing).
 */
export function openExportPart(store: AppStore, id: string, choice?: QuickChoice, conflict?: string): void {
  void store
    .getState()
    .ui.goToPage("fabricate")
    .then(() => {
      const s = store.getState();
      if (s.ui.page !== "fabricate") return;
      s.fabricate.setComponents([id]);
      // Exactly the flyout's request (`quickRequest`): the defaults for all it does not offer, never what an earlier Fabricate session left in the panel.
      if (choice !== undefined) s.fabricate.setPanel({ ...DEFAULT_PANEL, format: choice.format, instances: choice.instances });
      // A quick export the design outran (A3): the panel says nothing was written over a fresh dry run.
      if (conflict !== undefined) s.fabricate.exportConflict(conflict);
    });
}
