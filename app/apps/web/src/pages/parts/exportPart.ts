import type { AppStore } from "../../state/store.ts";

/** Export…: Fabricate with this part chosen. Not at all when the person stayed to keep what they were typing. */
export function exportPart(store: AppStore, id: string): void {
  void store
    .getState()
    .ui.goToPage("fabricate")
    .then(() => {
      const s = store.getState();
      if (s.ui.page === "fabricate") s.fabricate.setPart(id);
    });
}
