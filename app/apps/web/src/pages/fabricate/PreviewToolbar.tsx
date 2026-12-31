/**
 * The viewport toolbar row under the Fabricate previews (R7.4, mockups 04
 * to 06): the usual View chips and Units, then Print bed (print placement),
 * Shadows, Section and Dimensions for the 3D preview (deviation 20: no
 * Explode, no Show internals); Front and Grid for the 1:1 outline. Shown
 * only while a preview is on screen.
 */
import type { ViewId } from "@rw/contracts";
import { LockedUnits, ViewportToolbar, type ViewChip } from "../../shell/ViewportToolbar.tsx";
import { useAppState, type AppStore } from "../../state/store.ts";
import { VIEW_IDS, VIEW_LABELS } from "../../viewport/views.ts";
import { chosenCount } from "./model.ts";
import { usePreviewUi, type PreviewUi } from "./previewUi.ts";

/** Why the previews' Units stay mm: what the files hold. */
export const OUTLINE_UNITS = "outlines are drawn 1:1 in millimetres";
export const PART_UNITS = "exported parts are measured in millimetres";

const chipToView = (chip: ViewChip): ViewId => VIEW_IDS.find((v) => VIEW_LABELS[v] === chip) ?? "iso";

function Check({ testId, label, on, set }: { testId: string; label: string; on: boolean; set: (on: boolean) => void }) {
  return (
    <label className="rw-check">
      <input type="checkbox" data-testid={testId} checked={on} onChange={(e) => set(e.currentTarget.checked)} />
      <span>{label}</span>
    </label>
  );
}

export function PreviewToolbar({ store, ui }: { store: AppStore; ui: PreviewUi }) {
  const look = usePreviewUi(ui);
  const shown = useAppState(store, (s) => s.fabricate.view === "preview" && s.fabricate.result === null && chosenCount(s.fabricate) > 0);
  const format = useAppState(store, (s) => s.fabricate.panel.format);
  const placement = useAppState(store, (s) => s.fabricate.dry.out?.options?.placement ?? s.fabricate.panel.placement ?? "print");
  if (!shown) return null;
  if (format === "dxf" || format === "svg") {
    return (
      <div className="rw-toolbar" data-rw-region="viewport-toolbar" data-testid="viewport-toolbar">
        <span className="rw-toolbar__label">View</span>
        <div className="rw-chips" role="radiogroup" aria-label="View">
          <button type="button" role="radio" className="rw-chip" data-testid="toolbar.view-chip" aria-checked>
            Front
          </button>
        </div>
        <div className="rw-toolbar__controls">
          <Check testId="fabricate.toolbar.grid" label="Grid" on={look.grid} set={(grid) => ui.set({ grid })} />
          <Check testId="fabricate.toolbar.dimensions" label="Dimensions" on={look.dimensions} set={(dimensions) => ui.set({ dimensions })} />
        </div>
        <span className="rw-toolbar__label">Units</span>
        <LockedUnits units="mm" reason={OUTLINE_UNITS} />
      </div>
    );
  }
  return (
    <ViewportToolbar view={VIEW_LABELS[look.view] as ViewChip} units="mm" unitsLocked={PART_UNITS} onViewChange={(chip) => ui.set({ view: chipToView(chip) })}>
      {placement === "print" && <Check testId="fabricate.toolbar.bed" label="Print bed" on={look.bed} set={(bed) => ui.set({ bed })} />}
      <Check testId="fabricate.toolbar.shadows" label="Shadows" on={look.shadows} set={(shadows) => ui.set({ shadows })} />
      <Check testId="fabricate.toolbar.dimensions" label="Dimensions" on={look.dimensions} set={(dimensions) => ui.set({ dimensions })} />
      <button type="button" role="switch" className="rw-switch" data-testid="fabricate.toolbar.section" aria-checked={look.section} onClick={() => ui.set({ section: !look.section })}>
        <span className="rw-switch__track" aria-hidden>
          <span className="rw-switch__thumb" />
        </span>
        Section
      </button>
    </ViewportToolbar>
  );
}
