/** Keeps the store's custom parts (`parts.list` and the open document) as the project has them, for the pages that show them. */
import { useEffect } from "react";
import { draftedParts } from "../../state/slices/partFeatures.ts";
import { useAppState, type AppStore } from "../../state/store.ts";
import { unbuilt } from "./model.ts";

/** How often a part that is being built is asked for again, in case its last push was missed (ms). */
const BUILD_POLL_MS = 3000;

/** Reads the parts again whenever the project changed: an edit here, by the agent or by another program, and each part a worker finishes. */
export function usePartsSync(store: AppStore): void {
  const connected = useAppState(store, (s) => s.project.connection === "open" && s.project.snapshot !== null);
  const history = useAppState(store, (s) => s.project.snapshot?.history ?? null);
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated ?? null);
  const waiting = useAppState(store, (s) => (s.parts.list ?? []).some((p) => unbuilt(p.state)));
  useEffect(() => {
    if (connected) void store.getState().parts.refresh();
  }, [store, connected, history, evaluated]);
  const drafted = useAppState(store, (s) => draftedParts(s.parts, s.ui.units).join());
  useEffect(() => {
    if (connected) void store.getState().parts.tellDrafts();
  }, [store, connected, drafted]);
  useEffect(() => {
    if (!connected || !waiting) return;
    const timer = setInterval(() => void store.getState().parts.refresh(), BUILD_POLL_MS);
    return () => clearInterval(timer);
  }, [store, connected, waiting]);
}
