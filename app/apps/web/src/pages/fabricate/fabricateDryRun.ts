/**
 * Keeps `fabricate.dry` answering the Export parts panel's request (R7.4): a
 * dry run of the same `export_file` call, sent only once the previous one has
 * returned, and only the latest state (`dryRun.ts`).
 *
 * Both halves of Fabricate run it: the page in the centre and the panel over
 * the agent pane. Either can be gone while the other stays (History Compare
 * stands in for the page; the panel's close leaves the page), and the panel's
 * button writes what the dry run named, so whichever is mounted keeps it
 * live (finding A2). They share one runner per store: one request at a time,
 * never one each.
 */
import { useEffect, useMemo, useRef } from "react";
import type { RpcParams } from "@rw/contracts";
import type { RpcLike } from "../../state/rpc.ts";
import { useAppState, type AppStore } from "../../state/store.ts";
import { failureText } from "../../state/writeWords.ts";
import { latestWins, type LatestWins } from "./dryRun.ts";
import { exportBasis, ownValues } from "./customPart.ts";
import { componentIndex, dryRunParams, IDLE_DRY, partRequest, requestKey, withoutHiddenSlots } from "./model.ts";

interface Shared {
  client: RpcLike;
  runner: LatestWins<RpcParams<"export.file">>;
  users: number;
}

const shared = new WeakMap<AppStore, Shared>();

function acquire(store: AppStore, client: RpcLike): Shared {
  const had = shared.get(store);
  if (had !== undefined && had.client === client) {
    had.users += 1;
    return had;
  }
  const fab = () => store.getState().fabricate;
  const runner = latestWins(
    (params: RpcParams<"export.file">) => client.call("export.file", params),
    (key, outcome) => fab().setDry(outcome.ok ? { status: "ready", out: outcome.value, error: null, key } : { status: "error", out: null, error: failureText(outcome.error), key }),
    // The last answer stays on screen, marked as being worked out again.
    () => fab().setDry({ ...fab().dry, status: "computing", error: null }),
  );
  const s: Shared = { client, runner, users: 1 };
  // A new client replaces the old runner; its users release their own.
  shared.set(store, s);
  return s;
}

function release(store: AppStore, s: Shared): void {
  s.users -= 1;
  if (s.users > 0) return;
  s.runner.dispose();
  if (shared.get(store) === s) shared.delete(store);
}

/** The request the panel stands for and its key, as the button and the page read them. */
export function useFabricateRequestKey(store: AppStore): string | null {
  const components = useAppState(store, (s) => s.fabricate.components);
  const part = useAppState(store, (s) => s.fabricate.part);
  const at = useAppState(store, (s) => s.fabricate.at);
  const panel = useAppState(store, (s) => s.fabricate.panel);
  const basis = useAppState(store, (s) => exportBasis(s, s.fabricate.part));
  return useMemo(() => requestKey(partRequest(components, panel, part, at), basis), [components, panel, part, at, basis]);
}

/** Runs the panel's dry runs while the caller is mounted. No client (a surface without an engine): nothing. */
export function useFabricateDryRun(store: AppStore, client: RpcLike | null): void {
  const projectId = useAppState(store, (s) => s.project.projectId);
  const evaluated = useAppState(store, (s) => s.project.snapshot?.evaluated?.components ?? null);
  const key = useFabricateRequestKey(store);
  // A write refused as `conflict` (A3) bumps `redo`: the same request on the same model is asked again, since the answer on screen named what was refused.
  const redo = useAppState(store, (s) => s.fabricate.redo);
  const asked = useRef(redo);
  useEffect(() => {
    if (client === null) return;
    const s = acquire(store, client);
    return () => release(store, s);
  }, [store, client]);
  useEffect(() => {
    if (client === null) return;
    const r = shared.get(store)?.runner;
    if (r === undefined) return;
    const f = store.getState().fabricate;
    // A slot setting whose control is hidden is not sent (R1.8): clear it, and ask on the next key.
    const clean = withoutHiddenSlots(componentIndex(evaluated), f.components, f.panel);
    if (clean !== f.panel) {
      f.setPanel({ tabSlots: null, slotClearance: null });
      return;
    }
    // The component whose values the file was to have is gone, or has none of its own any more.
    if (f.part !== null && f.at !== null && !ownValues(f.part, evaluated).some((c) => c.id === f.at)) {
      f.setPart(f.part);
      return;
    }
    const request = partRequest(f.components, f.panel, f.part, f.at);
    if (request === null || key === null || projectId === null) {
      r.request(null, null);
      if (f.dry !== IDLE_DRY) f.setDry(IDLE_DRY);
      return;
    }
    // Back with the same question answered: nothing to ask.
    if (f.dry.key === key && f.dry.status === "ready") return;
    if (asked.current !== redo) {
      asked.current = redo;
      // The runner skips a key it asked last; forget it so this one goes out (or joins the one already out).
      r.request(null, null);
    }
    r.request(key, { projectId, ...dryRunParams(request) });
  }, [store, client, key, projectId, evaluated, redo]);
}
