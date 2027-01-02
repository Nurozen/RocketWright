/**
 * The assembly model of one evaluated rocket, for every view that draws it:
 * typed components from rw-wasm's GLB, custom parts from the CAD worker's
 * meshes, cut components taken out of their parents, and the visual-only
 * detail (M3.0, I13) on top. A rocket without custom parts goes through
 * exactly what it did before there were any.
 */
import type { EvaluatedModel } from "@rw/contracts";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import type * as THREE from "three/webgpu";
import { applyDetail, defaultDetailRegistry, type ApplyDetailOptions } from "../detail/registry.ts";
import { applyCuts } from "./cuts.ts";
import type { ExplodeSpacing } from "./explode.ts";
import { glbModelHash, loadAssemblyGlb, type GlbDeps, type GlbSource } from "./glb-source.ts";
import { placedPart, type EvalComponent, type PartBody } from "./part-shapes.ts";
import { shapeNode, standInNode } from "./placed-parts.ts";
import { AssemblyModel, type PartMeta } from "./scene.ts";

/** Why a custom part is not drawn as itself. */
export interface UndrawnPart {
  id: string;
  name: string;
  /** `pending`: it is not built for these values. `cyclic`: it is made from itself. `missing`: it is built, and its shape is not at hand. */
  why: "pending" | "cyclic" | "missing";
  /** A box stands in for it; without one there is no size to draw. */
  box: boolean;
}

export interface LoadedAssembly {
  model: AssemblyModel;
  source: GlbSource;
  undrawn: UndrawnPart[];
  /** Settles when shapes that took longer than `patience` are in: load again then. */
  late: Promise<void> | null;
}

export interface LoadAssemblyOptions {
  spacing?: ExplodeSpacing;
  detail?: ApplyDetailOptions;
  /** How long to hold the picture back for the shapes of custom parts (ms). Default: until they are in. */
  patience?: number;
}

/** How long a view holds its picture back for custom parts: a build the Session is busy with can take minutes. */
export const PART_PATIENCE_MS = 4000;

const LATE = Symbol("late");

/** Adds the custom parts of `evaluated` to a parsed GLB scene. */
async function addPlacedParts(scene: THREE.Object3D, evaluated: EvaluatedModel, deps: GlbDeps, patience: number | undefined): Promise<Pick<LoadedAssembly, "undrawn" | "late">> {
  const placed = evaluated.components.flatMap((c) => {
    const part = placedPart(c);
    return part === null ? [] : [{ c, part }];
  });
  if (placed.length === 0) return { undrawn: [], late: null };
  const shapes = deps.parts;
  const waiting: Promise<unknown>[] = [];
  const undrawn: UndrawnPart[] = [];
  let timer: ReturnType<typeof setTimeout> | undefined;
  const timeUp = patience === undefined ? null : new Promise<typeof LATE>((done) => (timer = setTimeout(() => done(LATE), patience)));
  const bodiesOf = async ({ part }: (typeof placed)[number]): Promise<PartBody[] | null> => {
    if (shapes === undefined || part.status !== "current") return null;
    // A shape that cannot be had is a box; the rest of the rocket is drawn all the same.
    const got = shapes.bodies(part, evaluated.parts?.[part.document]?.key ?? null).catch((e: unknown) => {
      console.warn(`part ${part.document}:`, e);
      return null;
    });
    if (timeUp === null) return got;
    const first = await Promise.race([got, timeUp]);
    if (first !== LATE) return first;
    waiting.push(got.then((b) => (b === null ? new Promise<never>(() => undefined) : b)));
    return null;
  };
  const bodies = await Promise.all(placed.map(bodiesOf));
  clearTimeout(timer);
  for (const [i, { c, part }] of placed.entries()) {
    // rw-geom names the component and leaves it empty.
    for (const n of scene.children.filter((n) => n.name === c.id)) scene.remove(n);
    const box = shapes?.box(c) ?? (part.solid != null ? { min: part.solid.min, max: part.solid.max } : null);
    const made = bodies[i] ?? null;
    if (made !== null && box !== null) {
      scene.add(shapeNode(c, part, made, box));
      continue;
    }
    if (box !== null) scene.add(standInNode(c, part, box));
    undrawn.push({ id: c.id, name: c.name, why: part.status === "current" ? "missing" : part.status, box: box !== null });
  }
  return { undrawn, late: waiting.length > 0 ? Promise.race(waiting).then(() => undefined) : null };
}

export const partMeta = (components: readonly EvalComponent[]): Record<string, PartMeta> =>
  Object.fromEntries(components.map((c) => [c.id, { name: c.name, appearance: c.appearance ?? null, parent: c.parent ?? null }]));

/** Builds the model of `evaluated`; the caller owns it (`dispose`). */
export async function loadAssembly(evaluated: EvaluatedModel, deps: GlbDeps, opts: LoadAssemblyOptions = {}): Promise<LoadedAssembly> {
  const glb = await loadAssemblyGlb(evaluated, deps);
  const ab = glb.bytes.buffer.slice(glb.bytes.byteOffset, glb.bytes.byteOffset + glb.bytes.byteLength) as ArrayBuffer;
  const { scene } = await new GLTFLoader().parseAsync(ab, "");
  // Cut components (vents, slots) come out of their parents before the model is built (R2.4).
  const cuts = await applyCuts(scene);
  // The fixture rocket is not this one: this one's parts have no place in it.
  const parts = glb.source === "rw-wasm" ? await addPlacedParts(scene, evaluated, deps, opts.patience) : { undrawn: [], late: null };
  const model = new AssemblyModel(scene, partMeta(evaluated.components), glbModelHash(glb.bytes), opts.spacing);
  model.cutReport = cuts;
  if (evaluated.components.length > 0) {
    const applied = applyDetail(model, evaluated.components, defaultDetailRegistry(), opts.detail);
    model.detailReport = applied.report;
    model.onDispose(applied.dispose);
  }
  return { model, source: glb.source, ...parts };
}
