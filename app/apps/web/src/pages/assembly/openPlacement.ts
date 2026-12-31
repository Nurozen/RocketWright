import { componentRef, type AppStore, type Placing } from "../../state/index.ts";

/** Opens the Placement panel, on the page it is on. */
export function openPlacement(store: AppStore, placing: Placing): void {
  const { ui, selection } = store.getState();
  if ("id" in placing && !selection.refs.includes(componentRef(placing.id))) selection.select([componentRef(placing.id)], "tree");
  if (ui.page === "assembly") {
    const { draft } = store.getState();
    // Opened on another part while one is being placed: that one is placed first, as leaving the page would.
    if (ui.placing === null || draft.ops.length === 0) ui.setPlacing(placing);
    else void draft.commit().then(() => ui.setPlacing(placing), () => undefined);
    return;
  }
  // A page change closes the panel, so it opens after that, and not at all when the person stayed.
  void ui.goToPage("assembly").then(() => {
    if (store.getState().ui.page === "assembly") store.getState().ui.setPlacing(placing);
  });
}
