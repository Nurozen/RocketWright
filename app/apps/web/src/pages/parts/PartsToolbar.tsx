/** The Parts page's tools, in the shell's toolbar row under the view. */
import { Icon } from "../../shell/Icon.tsx";
import { useAppState, type AppStore } from "../../state/store.ts";
import { usePartsUi, type PartsUi } from "./partsUi.ts";

export function PartsToolbar({ store, ui }: { store: AppStore; ui: PartsUi }) {
  const open = useAppState(store, (s) => s.parts.open);
  const { measure } = usePartsUi(ui);
  if (open === null) return null;
  return (
    <div className="rw-toolbar rw-part-tools" role="toolbar" aria-label="Part tools" data-rw-region="viewport-toolbar" data-testid="parts.tools">
      <div className="rw-part-tools__group">
        <button type="button" className="rw-part-tool" data-testid="parts.tool.measure" aria-pressed={measure} title="Measure (M)" onClick={() => ui.setMeasure(!measure)}>
          <Icon name="measure" size={20} />
          Measure
        </button>
      </div>
    </div>
  );
}
