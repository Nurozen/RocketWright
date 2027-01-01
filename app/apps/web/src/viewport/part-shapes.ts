/**
 * The shapes of the custom parts a rocket holds, for the assembly model. The
 * evaluated model says where a placed part is, how big it is and what it looks
 * like; its triangles are the CAD worker's, and the Session names them only in
 * its answers about the document: `part_get` for the part's own values, a dry
 * run for the values one component gives it. An answer is taken only when its
 * numbers are those of the model on screen, so an older or newer version of a
 * part is never drawn in the place of this one.
 */
import type { EvaluatedModel, PartMeshFile, schema } from "@rw/contracts";
import type { RpcLike } from "../state/rpc.ts";
import { loadPartMesh, type KernelMeshDeps } from "./kernel-source.ts";

export type PlacedPart = schema.PlacedPart;
export type EvalComponent = EvaluatedModel["components"][number];

export interface PartBody {
  /** The body's lasting name. */
  body: string;
  mesh: PartMeshFile;
}

/** Corners in the part's own axes, metres. */
export interface PartBox {
  min: readonly [number, number, number];
  max: readonly [number, number, number];
}

export interface PartShapes {
  /** The bodies of `placed` as it is in this model, or `null` when they are not at hand. */
  bodies: (placed: PlacedPart, ownKey: string | null) => Promise<PartBody[] | null>;
  /**
   * How big `component` is: its size in this model; while it waits for its
   * build, the one it was last built at, or the last one seen here.
   */
  box: (component: EvalComponent) => PartBox | null;
}

/** Bodies kept by their mesh keys, and parts by their row keys. */
const KEPT_MESHES = 64;
const KEPT_PARTS = 64;

/** The component's custom part, when it is one. */
export function placedPart(c: EvalComponent): PlacedPart | null {
  return c.shape.type === "part" ? c.shape : null;
}

/** A parameter's value as an edit takes it: the model holds SI. */
function editValue(p: schema.EvalParam): unknown {
  // To the last digit but one: 0.07 m is 70 mm and not 70.00000000000001 mm, which would be another part to build.
  if (p.dim === "length") return `${Number((p.value * 1000).toPrecision(15))} mm`;
  if (p.dim === "angle") return `${p.value} rad`;
  return p.value;
}

/** Whether an answer about the document is about the part the model holds. */
export function sameNumbers(solid: schema.PartSolid, n: schema.PartNumbers | null | undefined): boolean {
  if (n == null || n.bodies !== solid.bodies) return false;
  const near = (a: number, b: number): boolean => Math.abs(a - b) <= 1e-5 + 1e-6 * Math.max(Math.abs(a), Math.abs(b));
  const point = (a: readonly number[], mm: readonly number[]): boolean => a.every((v, i) => near(v * 1e3, mm[i]!));
  return near(solid.volume * 1e9, n.volume_mm3) && near(solid.area * 1e6, n.area_mm2) && point(solid.center, n.center_mm) && point(solid.min, n.min_mm) && point(solid.max, n.max_mm);
}

function keep<V>(map: Map<string, V>, key: string, value: V, most: number): V {
  map.set(key, value);
  while (map.size > most) map.delete(map.keys().next().value!);
  return value;
}

/** The parts of one project, over its connection. What was fetched stays for as long as the project is open. */
export function projectPartShapes(client: Pick<RpcLike, "call">, projectId: string, httpBase: string, deps: KernelMeshDeps): PartShapes {
  const meshes = new Map<string, Promise<PartMeshFile | null>>();
  const parts = new Map<string, Promise<PartBody[] | null>>();
  const boxes = new Map<string, PartBox>();

  const mesh = (key: string, remake: () => Promise<unknown>): Promise<PartMeshFile | null> => {
    const kept = meshes.get(key);
    if (kept !== undefined) return kept;
    const got = keep(meshes, key, loadPartMesh(httpBase, projectId, key, deps, remake), KEPT_MESHES);
    // What was not there this time may be there after the next build.
    const forget = (): void => void meshes.delete(key);
    got.then((m) => m === null && forget(), forget);
    return got;
  };

  const ask = async (placed: PlacedPart, solid: schema.PartSolid, own: boolean): Promise<PartBody[] | null> => {
    const params = Object.entries(placed.params ?? {});
    if (!own && params.length === 0) return null;
    const look = (): Promise<schema.PartGetOut | schema.PartEditOut> =>
      own
        ? client.call("part.get", { projectId, part: placed.document, outline: true, meshes: true })
        : client.call("part.edit", { projectId, part: placed.document, dry_run: true, ops: params.map(([name, p]) => ({ op: "set_param", name, value: editValue(p!) })) });
    const answer = await look();
    const named = answer.meshes ?? [];
    if (named.length === 0 || !sameNumbers(solid, answer.numbers)) return null;
    const files = await Promise.all(named.map(async ({ body, key }) => ({ body, mesh: await mesh(key, look) })));
    return files.every((f): f is PartBody => f.mesh !== null) ? files : null;
  };

  return {
    bodies: (placed, ownKey) => {
      const key = placed.key ?? null;
      const solid = placed.solid ?? null;
      if (key === null || solid === null) return Promise.resolve(null);
      const kept = parts.get(key);
      if (kept !== undefined) return kept;
      const got = keep(parts, key, ask(placed, solid, key === ownKey), KEPT_PARTS);
      const forget = (): void => void parts.delete(key);
      got.then((b) => b === null && forget(), forget);
      return got;
    },
    box: (c) => {
      const placed = placedPart(c);
      const known = placed?.solid ?? placed?.last_box ?? null;
      if (known !== null) boxes.set(c.id, { min: known.min, max: known.max });
      return boxes.get(c.id) ?? null;
    },
  };
}
