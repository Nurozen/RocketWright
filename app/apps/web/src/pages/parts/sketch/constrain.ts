/** The constraints: their names, what each can be put on, and where their marks stand. */
import type { IconName } from "../../../shell/Icon.tsx";
import { add, angleAt, mid, onCircle, sub, sweep, unit, type Geo, type Geometry } from "./geom.ts";
import { pointsOf, type Constraint, type Entity, type P2, type SketchFields } from "./model.ts";

type Takes = "point" | "line" | "round" | "ellipse" | "curve";

export interface ConstraintKind {
  type: string;
  title: string;
  icon: IconName;
  /** What it is put on, in the order the document wants; any of these. */
  on: readonly (readonly Takes[])[];
  hint: string;
}

export const CONSTRAINTS: readonly ConstraintKind[] = [
  { type: "coincident", title: "Coincident", icon: "sk-coincident", on: [["point", "point"], ["point", "curve"]], hint: "Pick a point, then a point or a curve it lies on" },
  { type: "horizontal", title: "Horizontal", icon: "sk-horizontal", on: [["line"], ["point", "point"]], hint: "Pick a line, or two points" },
  { type: "vertical", title: "Vertical", icon: "sk-vertical", on: [["line"], ["point", "point"]], hint: "Pick a line, or two points" },
  { type: "parallel", title: "Parallel", icon: "sk-parallel", on: [["line", "line"]], hint: "Pick two lines" },
  { type: "perpendicular", title: "Perpendicular", icon: "sk-perpendicular", on: [["line", "line"]], hint: "Pick two lines" },
  { type: "tangent", title: "Tangent", icon: "sk-tangent", on: [["line", "round"], ["round", "round"], ["line", "ellipse"], ["round", "ellipse"]], hint: "Pick a line or a round one, and what it touches" },
  { type: "equal", title: "Equal", icon: "sk-equal", on: [["line", "line"], ["round", "round"]], hint: "Pick two lines, or two circles or arcs" },
  { type: "midpoint", title: "Midpoint", icon: "sk-midpoint", on: [["point", "line"]], hint: "Pick a point, then the line it is the middle of" },
  { type: "concentric", title: "Concentric", icon: "sk-concentric", on: [["round", "round"], ["round", "ellipse"], ["ellipse", "ellipse"]], hint: "Pick two circles or arcs" },
  { type: "symmetric", title: "Symmetric", icon: "sk-symmetric", on: [["point", "point", "line"], ["line", "line", "line"]], hint: "Pick two points or two lines, then the line between them" },
  { type: "collinear", title: "Collinear", icon: "sk-collinear", on: [["line", "line"]], hint: "Pick two lines" },
  { type: "fix", title: "Fix", icon: "sk-fix", on: [["point"], ["curve"]], hint: "Pick what is to stay where it is" },
];
export const PIERCE: ConstraintKind = { type: "pierce", title: "Pierce", icon: "sk-pierce", on: [["point"]], hint: "" };
export const kindOfConstraint = (type: string): ConstraintKind => CONSTRAINTS.find((c) => c.type === type) ?? { ...PIERCE, type, title: type.charAt(0).toUpperCase() + type.slice(1) };

const fits = (g: Geo, takes: Takes): boolean => {
  switch (takes) {
    case "point":
      return g.kind === "point";
    case "line":
      return g.kind === "line";
    case "round":
      return g.kind === "circle" || g.kind === "arc";
    case "ellipse":
      return g.kind === "path" && g.of === "ellipse";
    case "curve":
      return g.kind !== "point" && !(g.kind === "path" && g.whole === true);
  }
};

/**
 * What it is put on, in the document's order, whatever order they were picked
 * in: `of` when they are what it takes, `more` when it wants another.
 */
export function fitting(kind: ConstraintKind, picked: readonly Geo[]): { of: string[] } | { more: true } | null {
  const own = picked.filter((g) => g.builtIn === true).length;
  if (own > 0 && kind.type === "fix") return null;
  let more = false;
  for (const want of kind.on) {
    if (picked.length > want.length) continue;
    const left = [...picked];
    const of: string[] = [];
    for (const w of want) {
      const i = left.findIndex((g) => fits(g, w));
      if (i !== -1) of.push(left.splice(i, 1)[0]!.id);
    }
    if (left.length > 0) continue;
    // Nothing is said of the origin and the axes alone; the other thing can still be picked after them.
    if (of.length < want.length) more = true;
    else if (own < picked.length) return { of };
  }
  return more ? { more } : null;
}

// ---- words --------------------------------------------------------------------------

/** What a person calls a thing of the sketch: by the shape it belongs to, else by its kind and place in the list. */
export function thingWords(fields: SketchFields, id: string): string {
  if (id === "origin") return "Origin";
  if (id === "x_axis") return "X axis";
  if (id === "y_axis") return "Y axis";
  const [own, part] = id.split(".");
  const e = fields.entities.find((x) => x.id === own);
  if (e === undefined) return "Something deleted";
  const cap = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);
  const nth = (x: Entity): string => `${x.type} ${fields.entities.filter((y) => y.type === x.type).indexOf(x) + 1}`;
  if (part !== undefined) return `${cap(nth(e))}, ${part}`;
  const shape = fields.shapes.find((s) => s.members.includes(e.id));
  if (shape !== undefined) return `${shape.name}, ${shape.type === "slot" ? `${e.type === "arc" ? "end" : "side"} ${shape.members.filter((m) => fields.entities.find((x) => x.id === m)?.type === e.type).indexOf(e.id) + 1}` : `side ${shape.members.indexOf(e.id) + 1}`}`;
  if (e.type !== "point") return cap(nth(e));
  const curve = fields.entities.find((x) => pointsOf(x).includes(e.id));
  if (curve === undefined) return cap(nth(e));
  if (curve.center === e.id) return `Centre of ${thingWords(fields, curve.id).toLowerCase()}`;
  if (curve.type === "spline" || curve.type === "text") return curve.type === "text" ? `Place of ${thingWords(fields, curve.id).toLowerCase()}` : `Point ${curve.through!.indexOf(e.id) + 1} of ${thingWords(fields, curve.id).toLowerCase()}`;
  const other = fields.entities.find((x) => x !== curve && x.construction === curve.construction && (x.start === e.id || x.end === e.id));
  return other === undefined ? `End of ${thingWords(fields, curve.id).toLowerCase()}` : `Corner of ${thingWords(fields, curve.id).toLowerCase()} and ${thingWords(fields, other.id).toLowerCase()}`;
}
export const constraintWords = (fields: SketchFields, c: Pick<Constraint, "type" | "of">): string => `${kindOfConstraint(c.type).title} · ${c.of.map((id) => thingWords(fields, id)).join(" and ")}`;

/** More curves than this are counted. */
const NAMED = 4;
export function curvesWords(fields: SketchFields, ids: readonly string[]): string {
  if (ids.length > NAMED) return `${ids.length} curves`;
  const all = [...new Set(ids.map((id) => thingWords(fields, id).toLowerCase()))];
  return all.length < 2 ? all.join() : `${all.slice(0, -1).join(", ")} and ${all.at(-1)}`;
}
const LOOP: Readonly<Record<string, string>> = { open: "is open", crossing: "crosses itself", empty: "encloses no area" };
/** An outline no feature can fill, by what its curves are called on the sheet. */
export const outlineWords = (fields: SketchFields, what: string, curves: readonly string[]): string => `the outline of ${curvesWords(fields, curves)} ${LOOP[what] ?? "is not closed"}`;

// ---- marks --------------------------------------------------------------------------

export interface Mark {
  /** The constraint's id, and which of its things this mark is beside. */
  id: string;
  of: string;
  type: string;
  /** On the sheet, and which way it stands off (a unit vector). */
  at: P2;
  off: P2;
}

/** One mark is enough where the thing alone, or the place, says the rest. */
const ONCE = new Set(["coincident", "midpoint", "concentric", "fix", "horizontal", "vertical", "pierce", "tangent"]);

export function marksOf(constraints: readonly Constraint[], all: Geometry, centre: P2): Mark[] {
  return constraints.flatMap((c) =>
    (ONCE.has(c.type) ? c.of.slice(0, 1) : c.type === "symmetric" ? c.of.slice(-1) : c.of).flatMap((id): Mark[] => {
      const g = all.get(id);
      if (g === undefined) return [];
      return [{ id: c.id, of: id, type: c.type, ...stand(g, centre) }];
    }),
  );
}

interface XY {
  x: number;
  y: number;
}
/** A mark is this wide, and this far from what it is beside (px). */
const MARK = 26;
const OFF = 19;

/** Where the marks go on the canvas so that none lies over another or over a number: beside its thing, then along it, then further off. */
export function spread(marks: readonly { at: XY; out: XY }[], taken: readonly (XY & { w: number })[]): XY[] {
  const put: XY[] = [];
  const free = (p: XY): boolean => !put.some((q) => Math.abs(q.x - p.x) < MARK - 1 && Math.abs(q.y - p.y) < MARK - 1) && !taken.some((t) => Math.abs(t.x - p.x) < (t.w + MARK) / 2 && Math.abs(t.y - p.y) < MARK - 1);
  for (const { at, out } of marks) {
    const spot = (row: number, k: number): XY => ({ x: at.x + out.x * (OFF + row * MARK) - out.y * k * MARK, y: at.y + out.y * (OFF + row * MARK) + out.x * k * MARK });
    const spots = [0, 1, 2, 3].flatMap((row) => [0, 1, -1, 2, -2].map((k) => spot(row, k)));
    put.push(spots.find(free) ?? spots[0]!);
  }
  return put;
}

function stand(g: Geo, centre: P2): { at: P2; off: P2 } {
  switch (g.kind) {
    case "point":
      return { at: g.at, off: unit([1, 1]) };
    case "line": {
      const u = unit(sub(g.b, g.a));
      const n: P2 = [-u[1], u[0]];
      const at = g.builtIn === true ? centreOn(g, centre) : mid(g.a, g.b);
      // Into the drawing: the dimensions stand outside it.
      const k = (at[0] - centre[0]) * n[0] + (at[1] - centre[1]) * n[1] > 0 ? -1 : 1;
      return { at, off: [k * n[0], k * n[1]] };
    }
    case "circle":
      return { at: onCircle(g.center, g.radius, Math.PI / 4), off: unit([1, 1]) };
    case "arc": {
      const from = angleAt(g.center, g.a);
      const angle = from + sweep(from, angleAt(g.center, g.b)) / 2;
      return { at: onCircle(g.center, g.radius, angle), off: [Math.cos(angle), Math.sin(angle)] };
    }
    case "path":
      return { at: g.runs[0]?.[0] ?? [0, 0], off: unit([1, 1]) };
  }
}

const centreOn = (g: Geo & { kind: "line" }, centre: P2): P2 => (g.a[1] === g.b[1] ? add([0, 0], [centre[0], 0]) : [0, centre[1]]);
