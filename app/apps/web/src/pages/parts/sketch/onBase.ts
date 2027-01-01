/** The part behind an open sketch, for what of it can be put in the drawing. */
import type * as THREE from "three/webgpu";
import { flatNormal, pickAt, project, type PickCamera } from "../../../viewport/topoPick.ts";
import type { Topo } from "../../../viewport/topo.ts";
import type { Ref } from "../featureForm.ts";
import type { PickModel } from "../PartPicking.tsx";
import type { SketchFrame } from "./frame.ts";
import type { P2, Solved } from "./model.ts";
import { runsOf, geometryOf } from "./geom.ts";

export type Base = Pick<PickModel, "index" | "bodies" | "words">;

/** What a click would take of the part: a corner before an edge before a face, and what is seen before what is behind it. A face has to be flat and to lie as the sketch does. */
export function underOf(base: Base, c: PickCamera, x: number, y: number, at: SketchFrame | null): Topo | null {
  const mesh = (t: Topo) => base.bodies.find((b) => b.body === t.body)!.mesh;
  const lies = (t: Topo): boolean => {
    const n = flatNormal(mesh(t), t.index);
    return n !== null && (at === null || Math.abs(n.dot(at.z)) > 1 - 1e-6);
  };
  return pickAt(base.index, c, x, y, { kinds: ["vertex", "edge", "face"] }).map((h) => h.topo).find((t) => t.kind !== "face" || lies(t)) ?? null;
}

/** Null for one that nothing can refer to. */
export const refTo = (t: Topo): Ref | null => (t.name === "" ? null : { [t.kind]: t.name });

/** Its lines on the canvas; a face is filled by its triangles. */
export function traceOf(base: Base, t: Topo, c: PickCamera): { d: string; filled: boolean } | { x: number; y: number } | null {
  const mesh = base.bodies.find((b) => b.body === t.body)?.mesh;
  if (mesh === undefined) return null;
  const place = (p: readonly [number, number, number] | THREE.Vector3) => project(c, p);
  if (t.kind === "vertex") return place(mesh.vertices[t.index]!.position as readonly [number, number, number]);
  const path = (n: number, of: (i: number) => readonly [number, number, number]): string =>
    Array.from({ length: n }, (_, i) => place(of(i)))
      .flatMap((q, i) => (q === null ? [] : [`${i === 0 ? "M" : "L"}${q.x.toFixed(1)} ${q.y.toFixed(1)}`]))
      .join("");
  if (t.kind === "edge") {
    const { points } = mesh.edges[t.index]!;
    return { d: path(points.length / 3, (i) => [points[3 * i]!, points[3 * i + 1]!, points[3 * i + 2]!]), filled: false };
  }
  const f = mesh.faces[t.index]!;
  const corner = (i: number): readonly [number, number, number] => {
    const v = 3 * mesh.triangles[i]!;
    return [mesh.positions[v]!, mesh.positions[v + 1]!, mesh.positions[v + 2]!];
  };
  return { d: Array.from({ length: f.triangleCount }, (_, k) => `${path(3, (i) => corner(3 * (f.firstTriangle + k) + i))}Z`).join(""), filled: true };
}

/**
 * What the CAD worker calls the round and flat walls of a component of the
 * rocket (`ComponentShape` in `rw-part/src/worker/typed.rs`), and what a person
 * does. Not every component has each: the session is asked, and what it cannot
 * find or cannot see square on is not offered.
 */
export const ON_COMPONENT: readonly { ref: Ref; words: string }[] = [
  { ref: { edge: "fore|outer" }, words: "Outside, fore end" },
  { ref: { edge: "bore|fore" }, words: "Bore, fore end" },
  { ref: { edge: "aft|outer" }, words: "Outside, aft end" },
  { ref: { edge: "aft|bore" }, words: "Bore, aft end" },
  { ref: { face: "fore" }, words: "Fore end, whole" },
  { ref: { face: "aft" }, words: "Aft end, whole" },
  { ref: { face: "flat_a" }, words: "Side, whole" },
  { ref: { face: "root" }, words: "Root, whole" },
  { ref: { face: "tip" }, words: "Tip, whole" },
];

/** Those of the rocket that are solids of their own with walls that have these names. */
export const projectable = (all: readonly { readonly id: string; readonly name: string; readonly shape: { readonly type: string } }[]): { id: string; name: string }[] => all.filter((c) => !SOFT.has(c.shape.type)).map((c) => ({ id: c.id, name: c.name }));
const SOFT = new Set<string>(["parachute", "streamer", "shock_cord", "mass_component", "part"]);

/** The outline an answer about `j1` gives, for a look before it is taken. */
export const ghostOf = (s: Solved): readonly (readonly P2[])[] => {
  const g = geometryOf({ on: {}, entities: [{ id: "j1", type: "projected", from: { edge: "" } }], constraints: [], dimensions: [], shapes: [] }, s).get("j1");
  return g === undefined ? [] : runsOf(g);
};
