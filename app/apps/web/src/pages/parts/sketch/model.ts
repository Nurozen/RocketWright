/**
 * The drawing that is open in sketch mode: the sketch's fields as the document
 * writes them, what the solver says of them, and the changes a person makes.
 * Pure. Ids made here are the window's own; the session gives lasting ones when
 * the sketch is written.
 */
import type { schema } from "@rw/contracts";
import type { DeepReadonly } from "../../../state/types.ts";
import type { Ref } from "../featureForm.ts";

export type P2 = readonly [number, number];
export type Solved = schema.PartSketchSolved;

export interface Entity {
  readonly id: string;
  readonly type: string;
  /** Where a point is; of a text, the point it starts at. */
  readonly at?: P2 | string;
  readonly start?: string;
  readonly end?: string;
  readonly center?: string;
  readonly major?: string;
  readonly through?: readonly string[];
  readonly radius?: number;
  readonly construction?: boolean;
  readonly [key: string]: unknown;
}
export interface Constraint {
  readonly id: string;
  readonly type: string;
  readonly of: readonly string[];
  readonly [key: string]: unknown;
}
export interface Dimension {
  readonly id: string;
  readonly type: string;
  readonly of: readonly string[];
  readonly name?: string;
  /** Absent for one that only shows what it measures. */
  readonly value?: string;
  readonly driven?: boolean;
  readonly along?: string;
  readonly supplement?: boolean;
  readonly [key: string]: unknown;
}
export interface Shape {
  readonly id: string;
  readonly type: string;
  readonly name: string;
  readonly members: readonly string[];
}
export interface SketchFields {
  readonly on: Ref;
  readonly entities: readonly Entity[];
  readonly constraints: readonly Constraint[];
  readonly dimensions: readonly Dimension[];
  readonly shapes: readonly Shape[];
  readonly [key: string]: unknown;
}

/** The lists of a sketch, in the order the session reads them. */
export const LISTS = ["entities", "constraints", "dimensions", "shapes"] as const;

export const ORIGIN = "origin";
export const X_AXIS = "x_axis";
export const Y_AXIS = "y_axis";
/** What every sketch has without drawing it. */
export const BUILT_IN: ReadonlySet<string> = new Set([ORIGIN, X_AXIS, Y_AXIS]);

const list = <T>(v: unknown): readonly T[] => (Array.isArray(v) ? (v as readonly T[]) : []);

export function sketchFields(raw: DeepReadonly<Record<string, unknown>>): SketchFields {
  const { kind: _, ...fields } = raw;
  return { ...fields, on: (raw["on"] ?? { plane: "xy" }) as Ref, entities: list<Entity>(raw["entities"]), constraints: list<Constraint>(raw["constraints"]), dimensions: list<Dimension>(raw["dimensions"]), shapes: list<Shape>(raw["shapes"]) };
}
export const emptySketch = (on: Ref): SketchFields => sketchFields({ on });

export const isDrawn = (f: SketchFields): boolean => LISTS.some((k) => f[k].length > 0);

const number = (id: string): number => Number(/\d+$/.exec(id)?.[0] ?? 0);
const all = (f: SketchFields): readonly { readonly id: string }[] => LISTS.flatMap((k) => [...f[k]]);

/** The points a curve is drawn through or from. */
export const pointsOf = (e: Entity): string[] => [e.start, e.end, e.center, e.major, typeof e.at === "string" ? e.at : undefined, ...(e.through ?? [])].filter((x) => x !== undefined);

/** What a text says and how, as the document writes it. */
export interface Lettering {
  readonly text: string;
  readonly font: string;
  readonly height: string;
  readonly turn?: string;
  readonly align?: string;
  readonly bold?: boolean;
  readonly italic?: boolean;
}

// ---- drawing -----------------------------------------------------------------------

/** Adds to a sketch, giving each new thing an id that nothing in it has. */
export class Draft {
  private next: number;
  readonly added: string[] = [];
  constructor(public fields: SketchFields) {
    this.next = Math.max(0, ...all(fields).map((x) => number(x.id))) + 1;
  }
  private put<K extends (typeof LISTS)[number]>(key: K, prefix: string, item: Omit<SketchFields[K][number], "id">): string {
    const id = `${prefix}${this.next++}`;
    this.fields = { ...this.fields, [key]: [...this.fields[key], { id, ...item }] };
    this.added.push(id);
    return id;
  }
  point(at: P2): string {
    return this.put("entities", "p", { type: "point", at: [at[0], at[1]] });
  }
  line(start: string, end: string, construction = false): string {
    return this.put("entities", "l", { type: "line", start, end, ...(construction ? { construction } : {}) });
  }
  circle(center: string, radius: number, construction = false): string {
    return this.put("entities", "c", { type: "circle", center, radius, ...(construction ? { construction } : {}) });
  }
  /** Counter-clockwise from `start` to `end`. */
  arc(center: string, start: string, end: string, construction = false): string {
    return this.put("entities", "a", { type: "arc", center, start, end, ...(construction ? { construction } : {}) });
  }
  ellipse(center: string, major: string, minor: number, construction = false): string {
    return this.put("entities", "e", { type: "ellipse", center, major, minor_radius: minor, ...(construction ? { construction } : {}) });
  }
  spline(through: readonly string[], closed: boolean, construction = false): string {
    return this.put("entities", "b", { type: "spline", through, ...(closed ? { closed } : {}), ...(construction ? { construction } : {}) });
  }
  /** `at` is the point it starts at, ends at or is about, as it is aligned. */
  text(at: string, words: Lettering, construction = false): string {
    return this.put("entities", "t", { type: "text", at, ...words, ...(construction ? { construction } : {}) });
  }
  projected(from: Ref, construction = false): string {
    return this.put("entities", "j", { type: "projected", from, ...(construction ? { construction } : {}) });
  }
  constrain(type: string, ...of: readonly string[]): string {
    return this.put("constraints", "k", { type, of });
  }
  dimension(d: Omit<Dimension, "id">): string {
    return this.put("dimensions", "d", d);
  }
  shape(type: string, title: string, members: readonly string[]): string {
    const names = new Set(this.fields.shapes.map((s) => s.name));
    let n = 1;
    while (names.has(`${title} ${n}`)) n++;
    return this.put("shapes", "s", { type, name: `${title} ${n}`, members });
  }
}

/** Takes things out, with what cannot be without them: what is said of them, the curves of a point, and the points of a curve that nothing else uses. */
export function without(fields: SketchFields, ids: readonly string[]): SketchFields {
  const gone = new Set(ids);
  const used = (id: string, by: readonly Entity[]): boolean => by.some((e) => !gone.has(e.id) && pointsOf(e).includes(id));
  for (const e of fields.entities) if (pointsOf(e).some((p) => gone.has(p))) gone.add(e.id);
  for (const e of fields.entities) if (gone.has(e.id)) for (const p of pointsOf(e)) if (!used(p, fields.entities)) gone.add(p);
  const stays = (x: { id: string; of: readonly string[] }): boolean => !gone.has(x.id) && !x.of.some((o) => gone.has(o.split(".")[0]!));
  return {
    ...fields,
    entities: fields.entities.filter((e) => !gone.has(e.id)),
    constraints: fields.constraints.filter(stays),
    dimensions: fields.dimensions.filter(stays),
    // A shape with a side less is no longer that shape.
    shapes: fields.shapes.filter((s) => !gone.has(s.id) && !s.members.some((m) => gone.has(m))),
  };
}

export const withItem = <K extends "entities" | "constraints" | "dimensions">(fields: SketchFields, key: K, id: string, change: Partial<SketchFields[K][number]>): SketchFields => ({ ...fields, [key]: (fields[key] as readonly { id: string }[]).map((x) => (x.id === id ? { ...x, ...change } : x)) });

/** Construction where it is drawn, and drawn where it is construction. */
export function toggleConstruction(fields: SketchFields, ids: readonly string[]): SketchFields {
  const curves = fields.entities.filter((e) => ids.includes(e.id) && e.type !== "point");
  const on = curves.some((e) => e.construction !== true);
  return { ...fields, entities: fields.entities.map((e) => (curves.includes(e) ? { ...e, construction: on } : e)) };
}

// ---- solving -----------------------------------------------------------------------

/** The positions are those of the drawing. A conflict's and a failure's are not. */
export const solves = (s: Solved): boolean => s.status === "full" || s.status === "under" || s.status === "over";

const TURN = 0.1;
/**
 * The drawing as the solver is given it. Two lines that lie along each other
 * and are to be square would stay so: the solver goes where the error gets
 * less, and to turn either way changes it by nothing. One is turned a little.
 */
export function startable(fields: SketchFields): SketchFields {
  const at = new Map(fields.entities.flatMap((e) => (e.type === "point" && typeof e.at === "object" ? [[e.id, e.at] as const] : [])));
  const moved = new Map<string, P2>();
  for (const c of fields.constraints) {
    if (c.type !== "perpendicular") continue;
    const ends = c.of.map((id) => fields.entities.find((e) => e.id === id && e.type === "line")).map((e) => (e === undefined ? null : ([at.get(e.start!), at.get(e.end!)] as const)));
    const [a, b] = ends.map((p) => (p?.[0] === undefined || p[1] === undefined ? null : ([p[1][0] - p[0][0], p[1][1] - p[0][1]] as const)));
    if (a == null || b == null || Math.abs(a[0] * b[1] - a[1] * b[0]) > 1e-3 * Math.hypot(...a) * Math.hypot(...b)) continue;
    const from = ends[1]![0]!;
    moved.set(fields.entities.find((e) => e.id === c.of[1])!.end!, [from[0] + b[0] - TURN * b[1], from[1] + b[1] + TURN * b[0]]);
  }
  return moved.size === 0 ? fields : { ...fields, entities: fields.entities.map((e) => (moved.has(e.id) ? { ...e, at: moved.get(e.id)! } : e)) };
}

/** The same sketch with its points where the solver put them. */
export function settled(fields: SketchFields, s: Solved): SketchFields {
  const turned = new Set(s.turned ?? []);
  return {
    ...fields,
    entities: fields.entities.map((e) => {
      if (e.type === "point") return s.points[e.id] === undefined ? e : { ...e, at: s.points[e.id]! };
      const radius = s.radii?.[e.id];
      // A projected edge has one too, and keeps it to itself.
      if (radius !== undefined && (e.type === "circle" || e.type === "ellipse")) return { ...e, [e.type === "ellipse" ? "minor_radius" : "radius"]: radius };
      return turned.has(e.id) ? { ...e, start: e.end!, end: e.start! } : e;
    }),
  };
}

export type StateOf = "full" | "under" | "conflict";

/** How each entity stands. `conflicts` are the ids of the constraints and dimensions that cannot all hold. */
export function standing(fields: SketchFields, s: Solved | null): { of(id: string): StateOf; conflicts: readonly string[] } {
  const conflicts = Object.entries(s?.rules ?? {}).flatMap(([id, rule]) => (rule === "conflicting" ? [id] : []));
  const at = new Set([...fields.constraints, ...fields.dimensions].flatMap((c) => (conflicts.includes(c.id) ? c.of : [])));
  const free = new Set(s?.free ?? []);
  return { conflicts, of: (id) => (at.has(id) ? "conflict" : free.has(id) ? "under" : "full") };
}

// ---- somebody else changed it -------------------------------------------------------

/**
 * What the person did to the sketch as it `was`, done to the sketch as it is
 * `now`: what only one of the two changed is as that one left it, and what both
 * changed is the person's. `mine` and `now` may have given one id to two things.
 */
export function rebased(was: SketchFields, mine: SketchFields, now: SketchFields): SketchFields {
  let next = Math.max(...[was, mine, now].flatMap(all).map((x) => number(x.id)), 0) + 1;
  const old = new Set(all(was).map((x) => x.id));
  const theirs = new Set(all(now).map((x) => x.id));
  const to = new Map(all(mine).flatMap((x) => (old.has(x.id) || !theirs.has(x.id) ? [] : [[x.id, x.id.replace(/\d+$/, String(next++))] as const])));
  const renamed = <T>(x: T): T => (to.size === 0 ? x : (JSON.parse(JSON.stringify(x), (_, v: unknown) => (typeof v === "string" ? (to.get(v) ?? v) : v)) as T));
  const same = (a: unknown, b: unknown): boolean => JSON.stringify(a) === JSON.stringify(b);
  const merge = <T extends { readonly id: string }>(a: readonly T[], b: readonly T[], c: readonly T[]): T[] => {
    const before = new Map(a.map((x) => [x.id, x]));
    const own = new Map(b.map((x) => [x.id, x]));
    const kept = c.flatMap((x): T[] => {
      const o = before.get(x.id);
      const m = own.get(x.id);
      if (o === undefined) return [x];
      if (m === undefined) return [];
      return [same(o, m) ? x : m];
    });
    return [...kept, ...b.filter((x) => !before.has(x.id)).map(renamed)];
  };
  const out: SketchFields = { ...now, ...Object.fromEntries(Object.keys(mine).filter((k) => !(LISTS as readonly string[]).includes(k) && !same(mine[k], was[k])).map((k) => [k, mine[k]])), entities: merge(was.entities, mine.entities, now.entities), constraints: merge(was.constraints, mine.constraints, now.constraints), dimensions: merge(was.dimensions, mine.dimensions, now.dimensions), shapes: merge(was.shapes, mine.shapes, now.shapes) };
  // Something of the one can be on what the other took away.
  const there = new Set([...out.entities.map((e) => e.id), ...BUILT_IN]);
  const lost = out.entities.filter((e) => pointsOf(e).some((p) => !there.has(p))).map((e) => e.id);
  const loose = [...out.constraints, ...out.dimensions].filter((c) => c.of.some((o) => !there.has(o.split(".")[0]!))).map((c) => c.id);
  return without(out, [...lost, ...loose]);
}
