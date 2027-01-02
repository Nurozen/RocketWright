/**
 * The meshes of the open part, fetched by their keys. A key names one mesh
 * for good, so what was fetched once is kept while the page is up, and a part
 * that is rebuilt fetches only the bodies that changed.
 */
import { useEffect, useRef, useState, type RefObject } from "react";
import type { PartMeshFile } from "@rw/contracts";
import { loadPartMesh, type KernelMeshDeps } from "../../viewport/kernel-source.ts";
import type { PartDoc } from "./model.ts";
import type { PartBodyMesh } from "./partScene.ts";

export type PartMeshes =
  | { phase: "none" }
  | { phase: "loading" }
  /** `part` and `keys` say what the bodies are of. */
  | { phase: "ready"; part: string; keys: string; bodies: PartBodyMesh[] }
  | { phase: "error"; message: string };

/** Enough for a few parts and their last edits. */
const KEPT = 48;

/** What a shape is made of: the saved part's, or that of a dry run. */
export interface Meshed {
  part: string;
  meshes?: PartDoc["meshes"];
}

export type MeshCache = Map<string, PartMeshFile>;

export const meshKeys = (of: Meshed | null): string => (of?.meshes ?? []).map((m) => `${m.body}=${m.key}`).join(" ");

/**
 * `cache` is given when two shapes on one page share most of their bodies.
 * `remake` has the session look at the part's meshes again. A shape that could
 * not be had is asked for once more with each new `news`: a mesh that is made
 * again has the key it had, so nothing else tells that it is back.
 */
export function usePartMeshes(httpBase: string, projectId: string, of: Meshed | null, deps: KernelMeshDeps, cache: RefObject<MeshCache>, remake: (part: string) => Promise<unknown>, news: unknown): PartMeshes {
  const [state, setState] = useState<PartMeshes>({ phase: "none" });
  const keys = meshKeys(of);
  const part = of?.part ?? null;
  const [tries, setTries] = useState(0);
  const failed = useRef(false);
  failed.current = state.phase === "error";
  useEffect(() => {
    if (failed.current) setTries((n) => n + 1);
  }, [news]);
  const asked = useRef("");
  useEffect(() => {
    if (part === null || keys === "") {
      setState({ phase: "none" });
      return;
    }
    let live = true;
    // What is wrong stays said while the same is tried again.
    const again = asked.current === `${part} ${keys}`;
    asked.current = `${part} ${keys}`;
    setState((s) => ((s.phase === "ready" && s.part === part && s.keys === keys) || (s.phase === "error" && again) ? s : { phase: "loading" }));
    const wanted = keys.split(" ").map((k) => ({ body: k.slice(0, k.lastIndexOf("=")), key: k.slice(k.lastIndexOf("=") + 1) }));
    Promise.all(
      wanted.map(async ({ body, key }): Promise<PartBodyMesh> => {
        const kept = cache.current.get(key);
        if (kept !== undefined) return { body, mesh: kept };
        const mesh = await loadPartMesh(httpBase, projectId, key, deps, () => remake(part));
        if (mesh === null) throw new Error("The part's shape is no longer at hand. It comes back when the part is built again.");
        cache.current.set(key, mesh);
        while (cache.current.size > KEPT) cache.current.delete(cache.current.keys().next().value!);
        return { body, mesh };
      }),
    ).then(
      (bodies) => {
        if (live) setState({ phase: "ready", part, keys, bodies });
      },
      (e: unknown) => {
        if (live) setState({ phase: "error", message: e instanceof Error ? e.message : String(e) });
      },
    );
    return () => {
      live = false;
    };
  }, [httpBase, projectId, part, keys, deps, remake, tries]);
  return state;
}
