/** The part behind an open sketch, for what of it can be put in the drawing. */
import type { schema } from "@rw/contracts";
import type * as THREE from "three/webgpu";
import { faceWords } from "../../../viewport/componentFaces.ts";
import { flatNormal, pickAt, project, type PickCamera, type TopoBody } from "../../../viewport/topoPick.ts";
import type { Topo } from "../../../viewport/topo.ts";
import type { Ref } from "../featureForm.ts";
import type { PickModel } from "../PartPicking.tsx";
import type { Seg } from "./arrange.ts";
import type { SketchFrame } from "./frame.ts";
import { cross, dist, sub } from "./geom.ts";
import type { P2 } from "./model.ts";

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

/** The straight edges of these bodies as they are seen from square over a sketch, each once; one that is seen end on is a point, and left out. */
export function outlineOn(bodies: readonly TopoBody[], at: SketchFrame): Seg[] {
  const out = new Map<string, Seg>();
  const v = at.origin.clone();
  for (const { mesh } of bodies)
    for (const { points } of mesh.edges) {
      const place = (i: number): P2 => {
        v.fromArray(points as unknown as number[], i).sub(at.origin);
        return [v.dot(at.x), v.dot(at.y)];
      };
      const [a, b] = [place(0), place(points.length - 3)];
      const long = dist(a, b);
      if (long < 1e-3) continue;
      const bent = Array.from({ length: points.length / 3 - 2 }, (_, i) => place(3 * (i + 1))).some((p) => Math.abs(cross(sub(b, a), sub(p, a))) / long > 1e-3);
      if (bent) continue;
      const key = [a, b].map((p) => p.map((n) => (Math.round(n * 1e3) + 0).toString()).join()).toSorted().join(" ");
      out.set(key, { a, b });
    }
  return [...out.values()];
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

const SIDE: Readonly<Record<string, string>> = { outer: "Outside", bore: "Bore", inner: "Inside" };
const END: Readonly<Record<string, string>> = { fore: "fore end", aft: "aft end" };
const first = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);

/** What a person calls an edge or a face of a component: its lasting name says where it is. */
export function outlineName({ kind, name }: Pick<schema.ComponentOutline, "kind" | "name">): string {
  if (kind === "face") return `${first(END[name] ?? faceWords(name))}, whole`;
  const [a = "", b = ""] = name.split("|");
  const [side, end] = [SIDE[a] ?? SIDE[b], END[a] ?? END[b]];
  return side !== undefined && end !== undefined ? `${side}, ${end}` : `${first(faceWords(a))} and ${faceWords(b)}`;
}

/** Those of the rocket that are solids of their own with walls that have these names. */
export const projectable = (all: readonly { readonly id: string; readonly name: string; readonly shape: { readonly type: string } }[]): { id: string; name: string }[] => all.filter((c) => !SOFT.has(c.shape.type)).map((c) => ({ id: c.id, name: c.name }));
const SOFT = new Set<string>(["parachute", "streamer", "shock_cord", "mass_component", "part"]);
