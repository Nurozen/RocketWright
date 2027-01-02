/**
 * A solver for the sketch mode's tests. It counts freedoms as the real one does
 * for the sketches drawn here, and makes lines level, upright and as long as
 * their sizes say; anything else it leaves where it was drawn. What fights is
 * for each test to say. What only the real solver knows is asserted in
 * `app/e2e/parts-sketch.spec.ts`. Test data only.
 */
import type { schema } from "@rw/contracts";
import { slab } from "./slabMeshes.ts";
import { flatNormal } from "../../viewport/topoPick.ts";
import { RpcCallError } from "../../state/rpc.ts";
import { sketchFields, type Constraint, type Entity, type P2, type SketchFields, type Solved } from "./sketch/model.ts";

const TWO = new Set(["fix", "midpoint", "concentric", "symmetric"]);
const isPoint = (f: SketchFields, id: string): boolean => id === "origin" || f.entities.some((e) => e.id === id && e.type === "point");

/** The numbers a constraint settles. */
const settles = (f: SketchFields, c: Constraint): number => (TWO.has(c.type) || (c.type === "coincident" && c.of.every((id) => isPoint(f, id))) ? 2 : 1);

type Curve = schema.PartSketchCurve;

const PLANES: Readonly<Record<string, schema.PartSketchFrame>> = {
  xy: { origin_mm: [0, 0, 0], x: [1, 0, 0], y: [0, 1, 0], normal: [0, 0, 1] },
  xz: { origin_mm: [0, 0, 0], x: [1, 0, 0], y: [0, 0, 1], normal: [0, -1, 0] },
  yz: { origin_mm: [0, 0, 0], x: [0, 1, 0], y: [0, 0, 1], normal: [1, 0, 0] },
};

export interface FakeSolver {
  /** The ids that cannot all hold, or null. */
  fights: (f: SketchFields) => readonly string[] | null;
  /** What a size comes to, in mm: every expression to the same, if it names what the plate has. */
  size: (value: string) => number;
  /** What a text, or a thing of the part or the rocket, looks like in the sketch. Throws for what is not there. */
  outline: (e: Entity) => readonly Curve[];
  /** Where a plane is. Throws for one that cannot be worked out. */
  lies: (on: Record<string, unknown>) => schema.PartSketchFrame;
  solve: (raw: Record<string, unknown>, drag?: { of: string; from?: P2; to: P2 }) => Solved;
  answer: (p: Record<string, unknown>) => schema.PartSketchOut;
  /** What it has been asked about, by the name it gave each: a frame of a drag may say no more than that. */
  drawings: Map<string, Record<string, unknown>>;
}

export function fakeSolver(over: Partial<Pick<FakeSolver, "fights" | "size" | "outline" | "lies">> = {}): FakeSolver {
  const drawings: FakeSolver["drawings"] = new Map();
  const me: FakeSolver = {
    fights: () => null,
    size(v) {
      const strange = /(?<![\w.])(?!params\.(?:width|half)\b|rocket\.|mm\b)[a-z_][\w.]*/i.exec(v.startsWith("=") ? v : "");
      if (strange !== null) throw new Error(`/dimensions/0/value: there is no \`${strange[0]}\``);
      return v.startsWith("=") ? 20 : Number.parseFloat(v);
    },
    outline(e) {
      if (e.type === "text") {
        const [w, h] = [6 * String(e["text"]).length, Number.parseFloat(String(e["height"]))];
        return [{ type: "line", from: [30, 30], to: [30 + w, 30] }, { type: "line", from: [30 + w, 30], to: [30, 30 + h] }];
      }
      return [{ type: "line", from: [0, 5], to: [30, 5] }];
    },
    lies(on) {
      const plane = PLANES[String(on["plane"])];
      if (plane !== undefined) return plane;
      const mesh = slab();
      const i = mesh.faces.findIndex((f) => f.name === on["face"]);
      const n = i === -1 ? null : flatNormal(mesh, i);
      // Anything else is a shelf over the slab.
      if (n === null) return { ...PLANES["xy"]!, origin_mm: [0, 0, 10] };
      const at = mesh.positions.slice(3 * mesh.triangles[3 * mesh.faces[i]!.firstTriangle]!);
      const d = n.x * at[0]! + n.y * at[1]! + n.z * at[2]!;
      const x = Math.abs(n.x) > 0.5 ? n.clone().set(0, 1, 0) : n.clone().set(1, 0, 0);
      const y = n.clone().cross(x);
      return { origin_mm: [n.x * d, n.y * d, n.z * d], x: [x.x, x.y, x.z], y: [y.x, y.y, y.z], normal: [n.x, n.y, n.z] };
    },
    solve(raw, drag): Solved {
      const f = sketchFields(raw);
      const at = new Map(f.entities.flatMap((e) => (e.type === "point" ? [[e.id, [...(e.at as P2)] as [number, number]] as const] : [])));
      at.set("origin", [0, 0]);
      const radii = Object.fromEntries(f.entities.flatMap((e) => (e.type === "circle" ? [[e.id, e.radius!]] : [])));
      const drawn = Object.fromEntries(f.entities.flatMap((e) => (e.type === "text" || e.type === "projected" ? [[e.id, [...me.outline(e)] as schema.PartSketchCurve[]]] : [])));
      const fights = me.fights(f);
      const sizes = f.dimensions.filter((d) => d.driven !== true);
      let freedom = 2 * (at.size - 1) + Object.keys(radii).length - f.entities.filter((e) => e.type === "arc").length;
      const rules: Record<string, schema.PartSketchRule> = {};
      for (const c of f.constraints) {
        const n = settles(f, c);
        rules[c.id] = n > freedom ? "redundant" : "satisfied";
        if (n <= freedom) freedom -= n;
      }
      for (const d of sizes) {
        me.size(d.value!);
        // A size on what another already sizes says nothing new.
        const again = freedom < 1 || sizes.some((o) => o !== d && o.id < d.id && JSON.stringify(o.of) === JSON.stringify(d.of));
        rules[d.id] = again ? "redundant" : "satisfied";
        if (!again) freedom--;
      }
      for (const id of fights ?? []) rules[id] = "conflicting";
      const base = { freedom, free: freedom === 0 ? [] : f.entities.map((e) => e.id), rules };
      if (fights !== null) return { ...base, status: "conflict", points: Object.fromEntries([...at].map(([id]) => [id, [0, 0]])), message: "they cannot all hold" };
      const held = new Set(["origin", ...f.constraints.flatMap((c) => (c.type === "coincident" && c.of.includes("origin") ? c.of : []))]);
      if (drag !== undefined) {
        const e = f.entities.find((x) => x.id === drag.of)!;
        const ends = e.type === "point" ? [e.id] : [e.start, e.end].filter((x) => x !== undefined);
        for (const id of ends) {
          const p = at.get(id)!;
          const by = drag.from ?? p;
          at.set(id, [p[0] + drag.to[0] - by[0], p[1] + drag.to[1] - by[1]]);
          held.add(id);
        }
      }
      relax(f, at, held);
      return {
        ...base,
        status: Object.values(rules).includes("redundant") ? "over" : freedom === 0 ? "full" : "under",
        points: Object.fromEntries(at),
        radii,
        drawn,
        driven: Object.fromEntries(f.dimensions.flatMap((d) => (d.driven === true ? [[d.id, lengthOf(f, at, d.of)]] : []))),
        ...(drag === undefined ? { regions: { closed: [], faults: open(f) } as unknown as schema.PartSketchRegions } : { drag: { at: drag.to as [number, number], reached: true, more: false } }),
      };
    },
    answer(p) {
      if (p["drawing"] !== undefined) {
        const of = drawings.get(String(p["drawing"]));
        if (of === undefined) throw new RpcCallError("api_error", "there is no such drawing any more", { code: "not_found", message: "" } as never);
        const { free: _f, rules: _r, ...solved } = me.solve(of, p["drag"] as never);
        return { part: p["part"], feature: "f900", solved } as schema.PartSketchOut;
      }
      const drawing = `d${drawings.size + 1}`;
      drawings.set(drawing, p["sketch"] as Record<string, unknown>);
      return { drawing, ...whole(p) };
    },
    drawings,
    ...over,
  };
  const whole = (p: Record<string, unknown>): schema.PartSketchOut => ({ part: p["part"] as string, feature: (p["feature"] as string | undefined) ?? "f900", solved: me.solve(p["sketch"] as Record<string, unknown>, p["drag"] as never), frame: me.lies(sketchFields(p["sketch"] as Record<string, unknown>).on) }) as schema.PartSketchOut;

  /** Each line in turn moves its end that nothing holds, until all is as it is said to be. */
  function relax(f: SketchFields, at: Map<string, [number, number]>, held: Set<string>): void {
    const line = (id: string): Entity | undefined => f.entities.find((e) => e.id === id && e.type === "line");
    const order = (e: Entity): [string, string] => (held.has(e.end!) && !held.has(e.start!) ? [e.end!, e.start!] : [e.start!, e.end!]);
    for (let turn = 0; turn < 12; turn++) {
      for (const d of f.dimensions) {
        const e = line(d.of[0]!);
        if (d.driven === true || d.type !== "length" || e === undefined) continue;
        const [a, b] = order(e);
        const [p, q] = [at.get(a)!, at.get(b)!];
        const l = Math.hypot(q[0] - p[0], q[1] - p[1]) || 1;
        const k = me.size(d.value!) / l;
        at.set(b, [p[0] + k * (q[0] - p[0]), p[1] + k * (q[1] - p[1])]);
        held.add(b);
      }
      for (const c of f.constraints) {
        const e = line(c.of[0]!);
        if (e !== undefined && (c.type === "horizontal" || c.type === "vertical")) {
          const [a, b] = order(e);
          const [p, q] = [at.get(a)!, at.get(b)!];
          at.set(b, c.type === "horizontal" ? [q[0], p[1]] : [p[0], q[1]]);
        } else if (c.type === "coincident" && c.of.every((id) => at.has(id))) at.set(c.of[0]!, [...at.get(c.of[1]!)!]);
      }
    }
  }
  return me;
}

function lengthOf(f: SketchFields, at: ReadonlyMap<string, readonly [number, number]>, of: readonly string[]): number {
  const e = f.entities.find((x) => x.id === of[0]);
  const [a, b] = [at.get(e?.start ?? of[0]!)!, at.get(e?.end ?? of[1]!)!];
  return Math.hypot(b[0] - a[0], b[1] - a[1]);
}

/** The lines whose ends nothing else has, as one outline. */
function open(f: SketchFields): { what: string; curves: string[]; at: P2[]; message: string }[] {
  const lines = f.entities.filter((e) => e.type === "line" && e.construction !== true);
  const uses = (p: string): number => lines.filter((l) => l.start === p || l.end === p).length;
  const loose = lines.filter((l) => uses(l.start!) === 1 || uses(l.end!) === 1);
  return loose.length === 0 ? [] : [{ what: "open", curves: lines.map((l) => l.id), at: [], message: "the loop is not closed" }];
}
