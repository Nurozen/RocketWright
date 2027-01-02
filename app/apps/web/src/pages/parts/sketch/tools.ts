/** The sketch toolbar's tools: what each is called, its key, and for those of the CAD worker what they ask for. */
import type { IconName } from "../../../shell/Icon.tsx";
import { CONSTRAINTS } from "./constrain.ts";
import type { DrawTool } from "./draw.ts";
import { add, dist, dot, mid, nearestOn, sub, unit, type Geo, type Geometry } from "./geom.ts";
import type { P2, SketchFields } from "./model.ts";
import type { SizeKind } from "./values.ts";

/** Trim, split and extend are done with the click; the others have a form. */
export type EditTool = "trim" | "extend" | "split" | "fillet" | "chamfer" | "offset" | "mirror" | "linear_pattern" | "circular_pattern";
export type SketchTool = "select" | DrawTool | "project" | "import" | EditTool | "dimension" | `constrain:${string}`;

export interface ToolInfo {
  title: string;
  icon: IconName;
  key?: string;
  hint: string;
}

export const TOOLS: Readonly<Record<string, ToolInfo>> = {
  select: { title: "Select", icon: "sk-select", hint: "Click to pick, drag to move what can still move" },
  line: { title: "Line", icon: "sk-line", key: "L", hint: "" },
  rectangle: { title: "Rectangle", icon: "sk-rectangle", key: "R", hint: "" },
  center_rectangle: { title: "Center rectangle", icon: "sk-center-rectangle", hint: "" },
  circle: { title: "Circle", icon: "sk-circle", key: "C", hint: "" },
  arc: { title: "Arc", icon: "sk-arc", key: "A", hint: "" },
  center_arc: { title: "Arc by its centre", icon: "sk-center-arc", hint: "" },
  slot: { title: "Slot", icon: "sk-slot", hint: "" },
  polygon: { title: "Polygon", icon: "sk-polygon", hint: "" },
  ellipse: { title: "Ellipse", icon: "sk-ellipse", hint: "" },
  spline: { title: "Spline", icon: "sk-spline", key: "S", hint: "" },
  text: { title: "Text", icon: "sk-text", hint: "" },
  project: { title: "Project", icon: "sk-project", key: "P", hint: "Click an edge, a corner or a flat face of the part, or take one of the rocket's from the list" },
  import: { title: "DXF or SVG", icon: "sk-import", hint: "Bring in the curves of a drawing" },
  point: { title: "Point", icon: "sk-point", hint: "" },
  trim: { title: "Trim", icon: "sk-trim", key: "T", hint: "Click the piece of a curve to cut away" },
  extend: { title: "Extend", icon: "sk-extend", hint: "Click a curve near the end that is to reach the next one" },
  split: { title: "Split", icon: "sk-split", hint: "Click where a curve is to be cut in two" },
  fillet: { title: "Fillet", icon: "fillet", hint: "Pick a corner, or the two curves that meet in it" },
  chamfer: { title: "Chamfer", icon: "chamfer", hint: "Pick a corner, or the two lines that meet in it" },
  offset: { title: "Offset", icon: "sk-offset", hint: "Pick a curve of the outline, then click on the side the copy goes to" },
  mirror: { title: "Mirror", icon: "mirror", hint: "Pick what to copy, then the line it is mirrored in" },
  linear_pattern: { title: "Linear pattern", icon: "linear-pattern", hint: "Pick what to copy, then a line that says which way" },
  circular_pattern: { title: "Circular pattern", icon: "circular-pattern", hint: "Pick what to copy, then the point it goes around" },
  dimension: { title: "Dimension", icon: "sk-dimension", key: "D", hint: "Pick one or two things, then click where the size goes" },
  ...Object.fromEntries(CONSTRAINTS.map((c) => [`constrain:${c.type}`, { title: c.title, icon: c.icon, hint: c.hint }])),
};

const DRAWN: ReadonlySet<string> = new Set<DrawTool>(["line", "rectangle", "center_rectangle", "circle", "arc", "center_arc", "slot", "polygon", "ellipse", "spline", "text", "point"]);
export const isDrawTool = (t: SketchTool): t is DrawTool => DRAWN.has(t);

// ---- the forms ----------------------------------------------------------------------

export interface Role {
  key: "of" | "by";
  title: string;
  takes: (g: Geo) => boolean;
  min: number;
  max: number;
}
export type FormField =
  | { key: string; title: string; type: "size"; kind: SizeKind; initial: string }
  | { key: string; title: string; type: "count"; initial: string }
  | { key: string; title: string; type: "flag" };
export interface ToolForm {
  roles: readonly Role[];
  fields: readonly FormField[];
}

const curve = (g: Geo): boolean => g.kind !== "point" && g.builtIn !== true;
const drawn = (g: Geo): boolean => g.builtIn !== true;
const straight = (g: Geo): boolean => g.kind === "line";
const size = (key: string, title: string, initial: string, kind: SizeKind = "length"): FormField => ({ key, title, type: "size", kind, initial });

export const FORMS: Readonly<Partial<Record<SketchTool, ToolForm>>> = {
  fillet: { roles: [{ key: "of", title: "Corner", takes: drawn, min: 1, max: 2 }], fields: [size("radius", "Radius", "3 mm")] },
  chamfer: { roles: [{ key: "of", title: "Corner", takes: drawn, min: 1, max: 2 }], fields: [size("distance", "Distance", "3 mm")] },
  offset: { roles: [{ key: "of", title: "Curves", takes: curve, min: 1, max: 100 }], fields: [size("distance", "Distance", "3 mm"), { key: "other", title: "Other side", type: "flag" }, { key: "alone", title: "Only what is picked", type: "flag" }] },
  mirror: { roles: [{ key: "of", title: "What to copy", takes: drawn, min: 1, max: 500 }, { key: "by", title: "Mirror line", takes: straight, min: 1, max: 1 }], fields: [] },
  linear_pattern: { roles: [{ key: "of", title: "What to copy", takes: drawn, min: 1, max: 500 }, { key: "by", title: "Along", takes: straight, min: 1, max: 1 }], fields: [{ key: "count", title: "How many", type: "count", initial: "3" }, size("spacing", "Spacing", "10 mm"), { key: "reversed", title: "The other way", type: "flag" }] },
  circular_pattern: { roles: [{ key: "of", title: "What to copy", takes: drawn, min: 1, max: 500 }, { key: "by", title: "Around", takes: (g) => g.kind === "point", min: 1, max: 1 }], fields: [{ key: "count", title: "How many", type: "count", initial: "4" }, size("step", "Angle between", "90 deg", "angle"), { key: "clockwise", title: "Clockwise", type: "flag" }] },
};

export interface FormState {
  picks: Readonly<Record<"of" | "by", readonly string[]>>;
  /** The role that what is picked goes into. */
  active: "of" | "by";
  values: Readonly<Record<string, string | boolean>>;
  /** Why it was not done. */
  why: string | null;
}
export const newForm = (form: ToolForm, picks: readonly string[], all: Geometry): FormState => {
  const [first] = form.roles;
  const of = picks.filter((id) => all.has(id) && first!.takes(all.get(id)!)).slice(0, first!.max);
  // With one role left to pick for, that is the next.
  return { why: null, picks: { of, by: [] }, active: of.length >= first!.min && form.roles.length > 1 ? "by" : "of", values: Object.fromEntries(form.fields.map((f) => [f.key, f.type === "flag" ? false : f.initial])) };
};

/** The two curves that end where a corner is. */
export function cornerOf(fields: SketchFields, id: string): string[] {
  const same = new Set([id]);
  for (const c of fields.constraints) if (c.type === "coincident" && c.of.length === 2 && c.of.some((x) => same.has(x))) for (const x of c.of) if (fields.entities.some((e) => e.id === x && e.type === "point")) same.add(x);
  return fields.entities.filter((e) => e.construction !== true && ((e.start !== undefined && same.has(e.start)) || (e.end !== undefined && same.has(e.end)))).map((e) => e.id);
}

/** The curves a fillet or a chamfer is between; null until there are two. */
export function twoCurves(fields: SketchFields, all: Geometry, picked: readonly string[]): [string, string] | null {
  const points = picked.filter((id) => all.get(id)?.kind === "point");
  const of = points.length === 1 ? cornerOf(fields, points[0]!) : picked;
  return of.length === 2 ? [of[0]!, of[1]!] : null;
}

/** A place beside a curve: on its left, or its right for the `other` side. */
export function besideOf(g: Geo, other: boolean): P2 {
  const k = other ? -1 : 1;
  if (g.kind === "line") return add(mid(g.a, g.b), unit([-(g.b[1] - g.a[1]), g.b[0] - g.a[0]]), k);
  if (g.kind === "circle" || g.kind === "arc") return add(g.center, [1, 0], g.radius * (other ? 0.5 : 1.5));
  return add(g.kind === "path" ? (g.runs[0]?.[0] ?? [0, 0]) : g.at, [0, k]);
}
/** Whether a place is on the side `besideOf` gives for `other`. */
export function sideOf(g: Geo, p: P2): boolean {
  if (g.kind === "circle" || g.kind === "arc") return dist(p, g.center) < g.radius;
  const q = nearestOn(g, p);
  return dot(sub(besideOf(g, true), besideOf(g, false)), sub(p, q)) > 0;
}

/** What the worker is asked for; null while something is missing. `sizes` are as the document writes them. */
export function toolOf(tool: SketchTool, f: FormState, sizes: Readonly<Record<string, string>>, fields: SketchFields, all: Geometry): Record<string, unknown> | null {
  const { of, by } = f.picks;
  const form = FORMS[tool];
  if (form === undefined || form.roles.some((r) => f.picks[r.key].length < r.min)) return null;
  const count = Number(f.values["count"]);
  switch (tool) {
    case "fillet":
    case "chamfer": {
      const two = twoCurves(fields, all, of);
      return two === null ? null : { do: tool, of: two, ...sizes };
    }
    case "offset":
      return { do: tool, of, ...sizes, toward: besideOf(all.get(of[0]!)!, f.values["other"] === true), ...(f.values["alone"] === true ? { alone: true } : {}) };
    case "mirror":
      return { do: tool, of, line: by[0] };
    case "linear_pattern":
      return { do: tool, of, along: { line: by[0], count, ...sizes, ...(f.values["reversed"] === true ? { reversed: true } : {}) } };
    case "circular_pattern":
      return { do: tool, of, center: by[0], count, ...sizes, ...(f.values["clockwise"] === true ? { clockwise: true } : {}) };
    default:
      return null;
  }
}
