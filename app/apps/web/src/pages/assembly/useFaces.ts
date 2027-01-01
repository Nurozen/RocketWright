import { useEffect, useMemo, useState } from "react";
import type { ComponentFaces, FaceSet } from "../../viewport/componentFaces.ts";
import type { Component } from "./placement.ts";

const NONE: ReadonlyMap<string, FaceSet> = new Map();

export interface Faces {
  /** What is known so far, by component. */
  known: ReadonlyMap<string, FaceSet>;
  /** The pointer is on this one: its faces are fetched before the others'. */
  want(component: string): void;
}

/** The faces of what the open placement is on, and of everything else while that is being picked. */
export function useFaces(source: ComponentFaces | null, modelHash: string | null, components: readonly Component[], on: string | null, armed: boolean, skip: ReadonlySet<string> | undefined): Faces {
  const [got, setGot] = useState<{ of: string | null; sets: ReadonlyMap<string, FaceSet> }>({ of: null, sets: NONE });
  const typed = (c: Component | undefined) => c !== undefined && c.shape.type !== "part" && !c.cut;
  const wanted = on === null ? "" : components.filter((c) => typed(c) && (c.id === on || (armed && skip?.has(c.id) !== true))).map((c) => c.id).join(" ");
  useEffect(() => {
    if (source === null || modelHash === null || wanted === "") return;
    let live = true;
    const ids = wanted.split(" ");
    // What it is on comes last, which is first.
    for (const id of [...ids.filter((i) => i !== on), ...ids.filter((i) => i === on)]) {
      void source.read(id, modelHash).then((set) => {
        if (live && set !== null) setGot((g) => (g.of === modelHash && g.sets.get(id) === set ? g : { of: modelHash, sets: new Map([...(g.of === modelHash ? g.sets : []), [id, set]]) }));
      });
    }
    return () => void (live = false);
  }, [source, modelHash, wanted, on]);
  const known = got.of === modelHash ? got.sets : NONE;
  return useMemo(() => ({ known, want: (id) => void (modelHash === null ? undefined : source?.read(id, modelHash)) }), [known, source, modelHash]);
}
