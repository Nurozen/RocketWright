/**
 * The Fabricate tab's centre and panel body until the Export parts panel
 * lands (R7.4; plan step 7.6 replaces both): what is chosen, from the
 * `fabricate` slice, and nothing that computes or exports.
 */
import { useAppState, type AppStore } from "../state/store.ts";
import { useCloseCover } from "./AgentCover.tsx";

export function FabricateStandIn({ store }: { store: AppStore }) {
  const count = useAppState(store, (s) => s.fabricate.components.length);
  return (
    <section className="rw-fabricate" data-testid="fabricate-page">
      <h1 className="rw-page-title" data-testid="page.title">
        Export preview
      </h1>
      <p className="rw-agent__hint">{count === 0 ? "Pick parts in the tree to export them." : `${count} ${count === 1 ? "component" : "components"} chosen.`}</p>
    </section>
  );
}

export function FabricatePanelStandIn({ store }: { store: AppStore }) {
  const components = useAppState(store, (s) => s.fabricate.components);
  return (
    <div className="rw-agent__body" data-testid="fabricate.components" data-count={components.length}>
      <p className="rw-agent__hint">{components.length === 0 ? "Pick parts in the tree to export them." : components.join(", ")}</p>
    </div>
  );
}

/** Cancel: back to the page Fabricate was opened from, and the chat. */
export function FabricateCancel() {
  const close = useCloseCover();
  return (
    <button type="button" className="rw-button" data-testid="fabricate.cancel" onClick={close}>
      Cancel
    </button>
  );
}
