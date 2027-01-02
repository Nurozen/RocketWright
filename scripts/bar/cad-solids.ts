/**
 * The solids of a rocket's custom parts, as the CAD bar's scorers look at them:
 * where every copy is, which two solids can touch, and whether the design check
 * has an answer for each of those and for the fit of each part in its tube.
 *
 * What can touch is worked out here, from the boxes in the evaluated model. The
 * check's own list would say nothing of a pair it left out.
 */
import type { Placed } from "./cad-score.ts";

// ---- what the product says of a rocket -----------------------------------------------------------

export type Vec = [number, number, number];

export interface Look {
  bodies?: string[];
  faces?: string[];
  look: { emission?: string; emission_strength?: number };
}

export interface ModelComponent extends Placed {
  parent?: string;
  roll?: number;
  radial?: number;
  cut?: boolean;
  appearance?: Look["look"] | null;
  anchors?: { x: number; r: number }[];
  shape: Placed["shape"] & { document?: string; key?: string; id?: number; status?: string };
}

export interface RocketModel {
  components: ModelComponent[];
  parts?: Record<string, { key?: string; row?: { key: string; looks?: Look[] } }>;
}

export interface Ref {
  component: string;
  copy?: number;
}

export interface CheckOut {
  diagnostics: { severity?: string; code: string; path?: string; message?: string }[];
  mass: { dry: number; liftoff: number; cg: number; components: { component: string; mass: number; cg: number }[] };
  solids?: {
    state: string;
    meetings?: { a: Ref; b: Ref; how: string; volume?: number; why?: string }[];
    fits?: { a: Ref; tube: string; clearance?: number; wall?: Ref; beyond: number[]; why?: string }[];
  };
}

/** One solid of a custom part in the rocket's axes, mm. */
export interface Copy {
  ref: Ref;
  document: string;
  parent: string;
  turn: number[][];
  at: Vec;
  min: Vec;
  max: Vec;
}

export const nameOf = (r: Ref): string => (r.copy === undefined ? r.component : `${r.component} (copy ${r.copy})`);
export const turned = (t: readonly (readonly number[])[], p: readonly number[]): Vec => [0, 1, 2].map((i) => t[i]!.reduce((s, v, k) => s + v * p[k]!, 0)) as Vec;
export const moved = (c: Copy, p: readonly number[]): Vec => turned(c.turn, p).map((v, i) => v + c.at[i]!) as Vec;

export function copiesOf(model: RocketModel): Copy[] {
  return model.components.flatMap((c) => {
    if (c.shape.type !== "part") return [];
    const { solid, mount } = c.shape;
    const pose = mount?.pose ?? { turn: [[1, 0, 0], [0, 1, 0], [0, 0, 1]], at: [c.x_fore - (solid?.min[0] ?? 0), 0, 0] };
    const several = c.instances?.length ? c.instances : [{ roll: 0, offset: [0, 0, 0] }];
    return several.map((copy, n): Copy => {
      const roll = (c.roll ?? 0) + copy.roll;
      const about = [[1, 0, 0], [0, Math.cos(roll), -Math.sin(roll)], [0, Math.sin(roll), Math.cos(roll)]];
      const turn = [0, 1, 2].map((i) => [0, 1, 2].map((k) => turned(about, pose.turn.map((r) => r[k]!))[i]!));
      const out = turned(about, [0, c.radial ?? 0, 0]);
      const at = turned(about, pose.at).map((v, i) => (v + out[i]! + copy.offset[i]!) * 1000) as Vec;
      const [lo, hi] = [(solid?.min ?? [0, 0, 0]).map((v) => v * 1000), (solid?.max ?? [0, 0, 0]).map((v) => v * 1000)];
      const corners = [0, 1, 2, 3, 4, 5, 6, 7].map((i) => turned(turn, [0, 1, 2].map((k) => (i & (1 << k) ? hi : lo)[k]!)).map((v, k) => v + at[k]!));
      return {
        ref: several.length > 1 ? { component: c.id, copy: n + 1 } : { component: c.id },
        document: String(c.shape.document),
        parent: c.parent ?? "",
        turn,
        at,
        min: [0, 1, 2].map((k) => Math.min(...corners.map((p) => p[k]!))) as Vec,
        max: [0, 1, 2].map((k) => Math.max(...corners.map((p) => p[k]!))) as Vec,
      };
    });
  });
}

// ---- the design check ------------------------------------------------------------------------------

/** Of no solid: what is packed, and what stands for something. */
const NO_SOLID = new Set(["shock_cord", "parachute", "streamer", "mass_component", "stage", "pod", "booster"]);
const HOLLOW = new Set(["body_tube", "inner_tube", "coupler", "centering_ring", "engine_block"]);
/** Boxes this near meet, mm. */
const TOUCH_MM = 1e-3;

/** How near and how far from the axis of the rocket the box of a part reaches. */
function reach(c: Copy): [number, number] {
  const near = [1, 2].map((k) => Math.max(0, c.min[k]!, -c.max[k]!));
  const far = [1, 2].map((k) => Math.max(Math.abs(c.min[k]!), Math.abs(c.max[k]!)));
  return [Math.hypot(...near), Math.hypot(...far)];
}

/** Every two solids that can touch: a part and another whose boxes meet, or a part and a component it reaches the wall of. */
export function pairsThatCanTouch(model: RocketModel): [Ref, Ref][] {
  const copies = copiesOf(model);
  const pairs: [Ref, Ref][] = [];
  for (const [i, a] of copies.entries()) {
    for (const b of copies.slice(i + 1)) if ([0, 1, 2].every((k) => a.min[k]! <= b.max[k]! + TOUCH_MM && b.min[k]! <= a.max[k]! + TOUCH_MM)) pairs.push([a.ref, b.ref]);
    const [near, far] = reach(a);
    for (const c of model.components) {
      const { type, id } = c.shape;
      if (type === "part" || NO_SOLID.has(type) || c.cut) continue;
      // The shoulder of a nose cone is beyond its aft station, and has an anchor there.
      const along = [c.x_fore, c.x_aft, ...(c.anchors ?? []).map((n) => n.x)].map((x) => x * 1000);
      const out = Math.max(...(c.anchors ?? []).map((n) => n.r * 1000));
      const bore = HOLLOW.has(type) && id !== undefined ? id * 500 : 0;
      if (a.min[0] <= Math.max(...along) + TOUCH_MM && a.max[0] >= Math.min(...along) - TOUCH_MM && near <= out + TOUCH_MM && far >= bore - TOUCH_MM) pairs.push([a.ref, { component: c.id }]);
    }
  }
  return pairs;
}

export const pairName = (a: Ref, b: Ref): string => [nameOf(a), nameOf(b)].sort().join(" and ");

/** What shares space, and every pair that can and has no answer. */
export function interferenceProblems(model: RocketModel, check: CheckOut): string[] {
  const bad: string[] = [];
  const { state, meetings = [] } = check.solids ?? { state: "missing" };
  if (state !== "done") bad.push(`the solids were not checked: ${state}`);
  const told = new Map(meetings.map((m) => [pairName(m.a, m.b), m]));
  for (const p of new Set([...pairsThatCanTouch(model).map(([a, b]) => pairName(a, b)), ...told.keys()])) {
    const m = told.get(p);
    if (!m) bad.push(`no answer for ${p}`);
    else if (m.how === "overlap") bad.push(`${p} share ${((m.volume ?? 0) * 1e9).toFixed(3)} mm^3`);
    else if (m.how !== "apart" && m.how !== "contact") bad.push(`${p} not checked${m.why ? `: ${m.why}` : ""}`);
  }
  return bad;
}

/** Whether every copy of a part is inside the bore of its tube and clear of what else is around it there, and the least room it has and to what. `tubes` has the tube of each part document. */
export function boreFits(model: RocketModel, check: CheckOut, tubes: Readonly<Record<string, string>>): { bad: string[]; room: string[] } {
  const bad: string[] = [];
  const room: string[] = [];
  for (const c of copiesOf(model)) {
    const tube = tubes[c.document];
    if (!tube) continue;
    const name = nameOf(c.ref);
    const fit = check.solids?.fits?.find((f) => nameOf(f.a) === name);
    if (!fit) bad.push(`no answer for ${name} in ${tube}`);
    else if (fit.tube !== tube) bad.push(`${name} is in ${fit.tube}, not in ${tube}`);
    else if (fit.clearance === undefined || fit.clearance === null) bad.push(`${name} in ${tube} not checked${fit.why ? `: ${fit.why}` : ""}`);
    else if (fit.clearance < -1e-6) bad.push(`${name} reaches ${(-fit.clearance * 1000).toFixed(3)} mm into the wall of ${fit.wall ? nameOf(fit.wall) : tube}`);
    else if (fit.beyond.some((b) => b > 1e-6)) bad.push(`${name} reaches ${fit.beyond.map((b) => (b * 1000).toFixed(3)).join(" and ")} mm out of the ends of ${tube}`);
    else room.push(`${name} ${(fit.clearance * 1000).toFixed(2)} mm to ${fit.wall ? nameOf(fit.wall) : tube}`);
  }
  if (!bad.length && !room.length) bad.push("no part is in a tube");
  return { bad, room };
}

/** The tube each part of the lit rocket is in. */
export const TUBES: Readonly<Record<string, string>> = { sled: "electronics_bay", carrier: "payload_tube", light_strip: "payload_tube" };

/** The components of the lit section: the clear tube, the carrier and the strips, however often each is there. */
export const sectionOf = (model: RocketModel): string[] => ["payload_tube", ...model.components.filter((c) => TUBES[c.shape.document ?? ""] === "payload_tube").map((c) => c.id)];
