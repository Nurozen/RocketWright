import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ComponentFaces, FaceSet } from "../../viewport/componentFaces.ts";
import type { Component } from "./placement.ts";

const NONE: ReadonlyMap<string, FaceSet> = new Map();

/** How long the pointer is over a component whose faces did not come before they are asked for again (ms). */
export const AGAIN_MS = 1000;

export interface Faces {
  /** What is known so far, by component. */
  known: ReadonlyMap<string, FaceSet>;
  /** The pointer is on this one: its faces are fetched before the others'. */
  want(component: string): void;
}

/** The faces of what the open placement is on, and of everything else while that is being picked. What did not come is asked for again when the engine is `ready`, and when it is wanted. */
export function useFaces(source: ComponentFaces | null, modelHash: string | null, components: readonly Component[], on: string | null, armed: boolean, skip: ReadonlySet<string> | undefined, ready: boolean): Faces {
  const [got, setGot] = useState<{ of: string | null; sets: ReadonlyMap<string, FaceSet> }>({ of: null, sets: NONE });
  const shown = useRef(modelHash);
  useEffect(() => void (shown.current = modelHash), [modelHash]);
  /** When the faces of a component last did not come, or came without a mesh to pick them on. */
  const missed = useRef(new Map<string, number>());
  const take = useCallback(
    (id: string): void => {
      if (source === null || modelHash === null) return;
      void source.read(id, modelHash).then((set) => {
        if (set?.mesh == null) missed.current.set(id, performance.now());
        else missed.current.delete(id);
        if (set === null || shown.current !== modelHash) return;
        setGot((g) => (g.of === modelHash && g.sets.get(id) === set ? g : { of: modelHash, sets: new Map([...(g.of === modelHash ? g.sets : []), [id, set]]) }));
      });
    },
    [source, modelHash],
  );
  const typed = (c: Component | undefined) => c !== undefined && c.shape.type !== "part" && !c.cut;
  const wanted = on === null ? "" : components.filter((c) => typed(c) && (c.id === on || (armed && skip?.has(c.id) !== true))).map((c) => c.id).join(" ");
  useEffect(() => {
    if (wanted === "") return;
    const ids = wanted.split(" ");
    // What it is on comes last, which is first.
    for (const id of [...ids.filter((i) => i !== on), ...ids.filter((i) => i === on)]) take(id);
  }, [take, wanted, on, ready]);
  const known = got.of === modelHash ? got.sets : NONE;
  const want = useCallback(
    (id: string): void => {
      if (performance.now() - (missed.current.get(id) ?? -Infinity) >= AGAIN_MS) take(id);
    },
    [take],
  );
  return useMemo(() => ({ known, want }), [known, want]);
}
