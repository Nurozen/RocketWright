/** Dimensions of a sketch: what one can be put on, what it measures, and the lines it is drawn with. */
import { add, angleAt, arcPoints, cross, dist, dot, footOn, len, meet, mid, onCircle, sub, sweep, unit, type Geo, type Geometry } from "./geom.ts";
import type { Dimension, P2 } from "./model.ts";
import type { SizeKind } from "./values.ts";

export type NewDimension = Pick<Dimension, "type" | "of" | "along" | "supplement">;

const round = (g: Geo): boolean => g.kind === "circle" || g.kind === "arc";
/** What a length is along: a line, or the short axis of an ellipse, which its radius is. */
const stretch = (g: Geo, type: string): readonly [P2, P2] | null => (g.kind === "line" && type === "length" ? [g.a, g.b] : g.kind === "path" && type === "radius" ? (g.short ?? null) : null);
const parallel = (a: Geo & { kind: "line" }, b: Geo & { kind: "line" }): boolean => Math.abs(cross(unit(sub(a.b, a.a)), unit(sub(b.b, b.a)))) < 1e-6;

/** Another thing can still be picked for a dimension that is on this one. */
export const takesMore = (g: readonly Geo[]): boolean => g.length === 1 && (g[0]!.kind === "point" || g[0]!.kind === "line");

/**
 * The dimension of one or two things; null when they have none. Where the label
 * is put says which of the ways between two points is meant.
 */
export function dimensionOf(picked: readonly Geo[], label: P2 | null): NewDimension | null {
  const [a, b] = picked;
  if (a === undefined) return null;
  if (b === undefined) {
    if (a.builtIn === true) return null;
    if (a.kind === "line") return { type: "length", of: [a.id] };
    return a.kind === "circle" ? { type: "diameter", of: [a.id] } : a.kind === "arc" || (a.kind === "path" && a.short !== undefined) ? { type: "radius", of: [a.id] } : null;
  }
  const middle = (g: Geo): Geo => (round(g) ? { id: g.id, construction: false, kind: "point", at: (g as Geo & { kind: "circle" }).center } : g);
  if (round(a) || round(b)) return null;
  const [p, q] = [middle(a), middle(b)];
  if (p.kind === "point" && q.kind === "point") return { type: "distance", of: [p.id, q.id], ...way(p.at, q.at, label) };
  if (p.kind === "point" && q.kind === "line") return { type: "distance", of: [p.id, q.id] };
  if (p.kind === "line" && q.kind === "point") return { type: "distance", of: [q.id, p.id] };
  if (p.kind !== "line" || q.kind !== "line") return null;
  if (parallel(p, q)) return { type: "distance", of: [p.id, q.id] };
  return { type: "angle", of: [p.id, q.id], ...(label !== null && inOther(p, q, label) ? { supplement: true } : {}) };
}

/** Straight across from the points is along an axis; beside the line between them is the straight distance. */
function way(a: P2, b: P2, label: P2 | null): Pick<Dimension, "along"> {
  const d = sub(b, a);
  if (label === null || Math.abs(d[0]) < 1e-9 || Math.abs(d[1]) < 1e-9) return {};
  const off = sub(label, mid(a, b));
  const [dx, dy] = [Math.abs(off[0]) - Math.abs(d[0]) / 2, Math.abs(off[1]) - Math.abs(d[1]) / 2];
  if (dy > 0 && dy >= dx) return { along: "x" };
  if (dx > 0) return { along: "y" };
  return {};
}

/** The label is between the lines where they make the wider, or narrower, of their two angles. */
function inOther(a: Geo & { kind: "line" }, b: Geo & { kind: "line" }, label: P2): boolean {
  const at = meet(a.a, a.b, b.a, b.b);
  if (at === null) return false;
  const [u, v] = [far(at, a), far(at, b)];
  const w = sub(label, at);
  // Between u and v, or between their opposites.
  return cross(u, w) * cross(w, v) < 0;
}

/** From a place on a line to the end of it that is further away. */
const far = (at: P2, g: Geo & { kind: "line" }): P2 => unit(sub(dist(at, g.a) > dist(at, g.b) ? g.a : g.b, at));

export const kindOf = (d: Pick<Dimension, "type">): SizeKind => (d.type === "angle" ? "angle" : "length");

/** What it measures (mm, degrees); null when a thing it is on is not there. */
export function measure(d: Pick<Dimension, "type" | "of" | "along" | "supplement">, all: Geometry): number | null {
  const [a, b] = d.of.map((id) => all.get(id));
  if (a === undefined) return null;
  switch (d.type) {
    case "length":
      return a.kind === "line" ? dist(a.a, a.b) : null;
    case "radius":
      return a.kind === "circle" || a.kind === "arc" ? a.radius : a.kind === "path" && a.short !== undefined ? dist(...a.short) : null;
    case "diameter":
      return a.kind === "circle" || a.kind === "arc" ? 2 * a.radius : null;
    case "distance": {
      const [p, q] = ends(a, b);
      if (p === null || q === null) return null;
      return d.along === "x" ? Math.abs(p[0] - q[0]) : d.along === "y" ? Math.abs(p[1] - q[1]) : dist(p, q);
    }
    case "angle": {
      if (a.kind !== "line" || b?.kind !== "line") return null;
      const at = meet(a.a, a.b, b.a, b.b);
      const [u, v] = at === null ? [unit(sub(a.b, a.a)), unit(sub(b.b, b.a))] : [far(at, a), far(at, b)];
      const angle = (Math.atan2(Math.abs(cross(u, v)), dot(u, v)) * 180) / Math.PI;
      return d.supplement === true ? 180 - angle : angle;
    }
    default:
      return null;
  }
}

/** The two places a distance is between. */
function ends(a: Geo, b: Geo | undefined): [P2 | null, P2 | null] {
  const p = a.kind === "point" ? a.at : a.kind === "line" ? (b?.kind === "line" && a.builtIn === true ? footOn(mid(b.a, b.b), a.a, a.b) : mid(a.a, a.b)) : null;
  if (p === null || b === undefined) return [p, null];
  if (b.kind === "point") return [a.kind === "line" ? footOn(b.at, a.a, a.b) : p, b.at];
  return [p, b.kind === "line" ? footOn(p, b.a, b.b) : null];
}

/** The lines of a dimension on the sketch, and where its number stands. */
export interface DimensionLines {
  label: P2;
  /** Thin lines from what is measured. */
  witness: readonly (readonly [P2, P2])[];
  /** The measuring line, with an arrow at each end it has one. */
  line: readonly P2[];
  arrows: readonly { at: P2; to: P2 }[];
  /** The number stands off the line's end. */
  leader?: true;
}

/** `offset` is where the label goes from the middle of what is measured (mm); `gap` is one pixel. */
export function linesOf(d: Pick<Dimension, "type" | "of" | "along" | "supplement">, all: Geometry, offset: P2, gap: number): DimensionLines | null {
  const [a, b] = d.of.map((id) => all.get(id));
  if (a === undefined) return null;
  const own = stretch(a, d.type);
  if ((d.type === "radius" || d.type === "diameter") && own === null) {
    if (a.kind !== "circle" && a.kind !== "arc") return null;
    const label = add(a.center, offset);
    const angle = angleAt(a.center, label);
    const on = onCircle(a.center, a.radius, angle);
    const inside = len(offset) < a.radius;
    const other = d.type === "diameter" ? onCircle(a.center, a.radius, angle + Math.PI) : a.center;
    return { label, witness: [], line: [other, inside ? on : label], arrows: [{ at: on, to: inside || d.type === "diameter" ? add(on, sub(on, a.center)) : a.center }, ...(d.type === "diameter" ? [{ at: other, to: add(other, sub(other, a.center)) }] : [])], leader: true };
  }
  if (d.type === "angle") {
    if (a.kind !== "line" || b?.kind !== "line") return null;
    const at = meet(a.a, a.b, b.a, b.b);
    if (at === null) return null;
    const [u, w] = [far(at, a), far(at, b)];
    const v: P2 = d.supplement === true ? [-w[0], -w[1]] : w;
    const [p, q] = cross(u, v) >= 0 ? [u, v] : [v, u];
    const from = Math.atan2(p[1], p[0]);
    const by = sweep(from, Math.atan2(q[1], q[0]));
    const r = Math.max(12 * gap, len(offset));
    const line = arcPoints(at, r, from, by);
    return { label: onCircle(at, r, from + by / 2), witness: [], line, arrows: [{ at: line[0]!, to: add(line[0]!, sub(line[0]!, line[1]!)) }, { at: line.at(-1)!, to: add(line.at(-1)!, sub(line.at(-1)!, line.at(-2)!)) }] };
  }
  const [p, q] = own ?? (d.type === "length" ? [null, null] : ends(a, b));
  if (p === null || q === null) return null;
  const middle = mid(p, q);
  const along: P2 = d.along === "x" ? [1, 0] : d.along === "y" ? [0, 1] : unit(sub(q, p));
  const out: P2 = [-along[1], along[0]];
  const h = dot(offset, out);
  const foot = (x: P2): P2 => add(x, out, dot(sub(middle, x), out) + h);
  const [s, t] = [foot(p), foot(q)];
  const side = (x: P2, y: P2): [P2, P2] => {
    const dir = dist(x, y) < 1e-9 ? ([0, 0] as P2) : unit(sub(y, x));
    return [add(x, dir, 3 * gap), add(y, dir, 5 * gap)];
  };
  // Along the line, the label can stand anywhere; past an end the line goes with it.
  const slide = dot(offset, along);
  const label = add(add(middle, out, h), along, slide);
  const half = dist(s, t) / 2;
  const line: P2[] = Math.abs(slide) > half ? [slide > 0 === dot(sub(t, s), along) > 0 ? s : t, label] : [s, t];
  const tight = dist(s, t) < 26 * gap;
  const away = (x: P2, y: P2): P2 => (tight ? y : add(x, sub(x, y)));
  return {
    label,
    witness: [side(p, s), side(q, t)],
    line: tight && line[1] !== label ? [add(s, unit(sub(s, t)), 14 * gap), add(t, unit(sub(t, s)), 14 * gap)] : line,
    arrows: [
      { at: s, to: away(s, t) },
      { at: t, to: away(t, s) },
    ],
  };
}

/** The middle of what is measured, which a label's offset is from. */
export function middleOf(d: Pick<Dimension, "type" | "of">, all: Geometry): P2 | null {
  const [a, b] = d.of.map((id) => all.get(id));
  if (a === undefined) return null;
  if (a.kind === "circle" || a.kind === "arc") return a.center;
  if (d.type === "angle") return a.kind === "line" && b?.kind === "line" ? meet(a.a, a.b, b.a, b.b) : null;
  const [p, q] = stretch(a, d.type) ?? (d.type === "length" ? [null, null] : ends(a, b));
  return p === null || q === null ? null : mid(p, q);
}

/**
 * Where the labels stand that nobody has put anywhere: outside the drawing,
 * each further out than the ones it would lie on. The document keeps no places.
 */
export function placed(dims: readonly Dimension[], all: Geometry, box: { min: P2; max: P2 } | null, gap: number): Map<string, P2> {
  const out = new Map<string, P2>();
  const taken: { along: P2; h: number; from: number; to: number }[] = [];
  const centre = box === null ? ([0, 0] as P2) : mid(box.min, box.max);
  for (const d of dims) {
    const m = middleOf(d, all);
    if (m === null) continue;
    const g = all.get(d.of[0]!)!;
    const own = stretch(g, d.type);
    if ((d.type === "radius" || d.type === "diameter") && own === null) {
      const r = (g as Geo & { kind: "circle" }).radius;
      out.set(d.id, onCircle([0, 0], r + 26 * gap, g.kind === "arc" ? angleAt(g.center, g.a) + sweep(angleAt(g.center, g.a), angleAt(g.center, g.b)) / 2 : Math.PI / 4));
      continue;
    }
    if (d.type === "angle") {
      out.set(d.id, [34 * gap, 0]);
      continue;
    }
    const [p, q] = own ?? (ends(g, all.get(d.of[1]!)) as [P2, P2]);
    // Always to the right or up, so two that lie over each other are seen to.
    const u = unit(sub(q, p));
    const along: P2 = d.along === "x" ? [1, 0] : d.along === "y" ? [0, 1] : u[0] < -1e-9 || (Math.abs(u[0]) <= 1e-9 && u[1] < 0) ? [-u[0], -u[1]] : u;
    const normal: P2 = [-along[1], along[0]];
    const size = Math.abs(dot(sub(q, p), along));
    // Away from the middle of the drawing, over its near side.
    const side = dot(sub(m, centre), normal) >= -1e-9 ? 1 : -1;
    const s0 = dot(m, along);
    const reach = Math.max(size / 2, 14 * gap);
    let h = dot(m, normal) + side * 26 * gap;
    const clash = (): boolean => taken.some((t) => Math.abs(cross(t.along, along)) < 1e-6 && Math.abs(t.h - h) < 20 * gap && s0 - reach < t.to && s0 + reach > t.from);
    for (let k = 0; k < 12 && clash(); k++) h += side * 24 * gap;
    taken.push({ along, h, from: s0 - reach, to: s0 + reach });
    const slide = size < 26 * gap ? size / 2 + 26 * gap : 0;
    out.set(d.id, add([normal[0] * (h - dot(m, normal)), normal[1] * (h - dot(m, normal))], along, slide));
  }
  return out;
}
