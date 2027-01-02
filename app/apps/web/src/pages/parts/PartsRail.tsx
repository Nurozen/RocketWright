/**
 * The Parts page's half of the left rail: the dialog of the feature being
 * made or changed, the open part's features, and its parameters. In a
 * narrow window they fold to a strip of icons, so the part keeps its room.
 */
import { useAppState, type AppStore } from "../../state/store.ts";
import { FeatureDialog } from "./FeatureDialog.tsx";
import { FeatureList } from "./FeatureList.tsx";
import { Parameters } from "./Parameters.tsx";
import { useNarrow, usePartsUi, type PartsUi } from "./partsUi.ts";

export function PartsRail({ store, ui }: { store: AppStore; ui: PartsUi }) {
  const list = useAppState(store, (s) => s.parts.list);
  const open = useAppState(store, (s) => s.parts.open);
  const read = useAppState(store, (s) => s.parts.doc);
  const doc = read?.part === open ? read : null;
  const narrow = useNarrow();
  const dialog = useAppState(store, (s) => s.parts.dialog);
  const { folded: chosen } = usePartsUi(ui);
  // A dialog has no room in the strip of icons.
  const folded = dialog === null && (chosen ?? narrow);
  if (list === null || list.length === 0) return <div className="rw-parts-rail" data-testid="parts.rail" data-folded="false" />;
  return (
    <div className="rw-parts-rail" data-testid="parts.rail" data-folded={folded ? "true" : "false"}>
      {dialog !== null && doc !== null && <FeatureDialog key={`${dialog.kind} ${dialog.feature}`} store={store} ui={ui} dialog={dialog} doc={doc} />}
      <FeatureList store={store} ui={ui} doc={doc} folded={folded} onFold={(f) => ui.fold(f)} />
      {!folded && dialog === null && <Parameters store={store} doc={doc} />}
    </div>
  );
}
