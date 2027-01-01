/**
 * What an end-to-end test can ask the Parts view: where things are on screen,
 * so it can point at them as a person does. Read-only, like the viewport's
 * own probe (`viewport/probe.ts`).
 */
import type { PartMeshFile } from "@rw/contracts";
import * as THREE from "three/webgpu";
import { topoKey, type Topo, type TopoKind } from "../../viewport/topo.ts";
import { anchorOf, pickAt, project, topoOf, type PickCamera } from "../../viewport/topoPick.ts";
import type { PickModel } from "./PartPicking.tsx";
import type { Sheet } from "./sketch/frame.ts";

export interface ProbedTopo {
  kind: TopoKind;
  key: string;
  name: string;
  words: string;
  /** Page coordinates of a point on it, one that no button lies over where there is one; null while the part itself is in front of it. */
  at: { x: number; y: number } | null;
}

export interface PartsProbe {
  topo(kind: TopoKind): ProbedTopo[];
  /** Page coordinates of a place on the open sketch's plane (mm). */
  sheet(at: readonly [number, number]): { x: number; y: number } | null;
}

/** Nothing to press stands over this place of the view: a drag handle does, or a dialog. */
const bare = ({ x, y }: { x: number; y: number }): boolean => document.elementFromPoint?.(x, y)?.closest("button, input, select, form") == null;

/** Places to try: a face's own middle may be too near an edge to be the face's. */
function pointsOn(mesh: PartMeshFile, t: Topo): THREE.Vector3[] {
  const anchor = anchorOf(mesh, t);
  const out = anchor === null ? [] : [anchor.point];
  if (t.kind === "edge") {
    const p = mesh.edges[t.index]!.points;
    const v = (k: number) => new THREE.Vector3().fromArray(p as unknown as number[], k);
    for (let k = 3; k < p.length; k += 3) for (const s of [0.25, 0.75]) out.push(v(k - 3).lerp(v(k), s));
  } else if (t.kind !== "vertex") {
    const f = t.kind === "face" ? mesh.faces[t.index]! : { firstTriangle: 0, triangleCount: mesh.triangles.length / 3 };
    const tri = new THREE.Triangle();
    const step = Math.max(1, Math.floor(f.triangleCount / 60));
    for (let i = f.firstTriangle; i < f.firstTriangle + f.triangleCount; i += step) {
      const v = (k: number, to: THREE.Vector3) => to.fromArray(mesh.positions as unknown as number[], 3 * mesh.triangles[3 * i + k]!);
      v(0, tri.a);
      v(1, tri.b);
      v(2, tri.c);
      out.push(tri.getMidpoint(new THREE.Vector3()));
    }
  }
  return out;
}

declare global {
  interface Window {
    __rwParts?: PartsProbe;
  }
}

export function registerPartsProbe(read: () => { model: PickModel; camera: PickCamera } | null, sheet: () => Sheet | null): () => void {
  const probe: PartsProbe = {
    topo(kind) {
      const now = read();
      const box = document.querySelector('[data-testid="parts.view"] canvas')?.getBoundingClientRect();
      if (now === null || box === undefined) return [];
      const { model, camera } = now;
      return topoOf(model.index, kind).map((t) => {
        let at: ProbedTopo["at"] = null;
        for (const point of pointsOn(model.bodies.find((b) => b.body === t.body)!.mesh, t)) {
          const p = project(camera, point);
          const first = p === null ? undefined : pickAt(model.index, camera, p.x, p.y, kind === "body" ? { filter: "body" } : {})[0];
          if (p === null || first === undefined || topoKey(first.topo) !== topoKey(t)) continue;
          const here = { x: box.left + p.x, y: box.top + p.y };
          at ??= here;
          if (bare(here)) {
            at = here;
            break;
          }
        }
        return { kind, key: topoKey(t), name: t.name, words: model.words.of(t).text, at };
      });
    },
    sheet(at) {
      const box = document.querySelector('[data-testid="parts.view"] canvas')?.getBoundingClientRect();
      const p = sheet()?.to(at) ?? null;
      return p === null || box === undefined ? null : { x: box.left + p.x, y: box.top + p.y };
    },
  };
  window.__rwParts = probe;
  return () => {
    if (window.__rwParts === probe) delete window.__rwParts;
  };
}
