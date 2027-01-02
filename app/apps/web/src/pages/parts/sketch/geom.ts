/** Where the things of a sketch are on its plane (mm), and what is near a place on it. Pure. */
import type { schema } from "@rw/contracts";
import { splineRun } from "./spline.ts";
import { ORIGIN, X_AXIS, Y_AXIS, type Entity, type P2, type SketchFields, type Solved } from "./model.ts";

type Curve = schema.PartSketchCurve;

export type Geo = { readonly id: string; readonly construction: boolean; readonly builtIn?: true } & (
  | { readonly kind: "point"; readonly at: P2 }
  | { readonly kind: "line"; readonly a: P2; readonly b: P2 }
  | { readonly kind: "circle"; readonly center: P2; readonly radius: number }
  /** Counter-clockwise from `a` to `b`. */
  | { readonly kind: "arc"; readonly center: P2; readonly radius: number; readonly a: P2; readonly b: P2 }
  /** Splines, ellipses, texts and outlines that are projected, as lines short enough to look round. `whole`: nothing can be put on it, for its pieces have no names. */
  | { readonly kind: "path"; readonly runs: readonly (readonly P2[])[]; readonly of: string; readonly whole?: true; /** Of an ellipse: from its centre to an end of the short axis. */ readonly short?: readonly [P2, P2] }
);

export const sub = (a: P2, b: P2): P2 => [a[0] - b[0], a[1] - b[1]];
export const add = (a: P2, b: P2, k = 1): P2 => [a[0] + k * b[0], a[1] + k * b[1]];
export const dot = (a: P2, b: P2): number => a[0] * b[0] + a[1] * b[1];
export const cross = (a: P2, b: P2): number => a[0] * b[1] - a[1] * b[0];
export const len = (a: P2): number => Math.hypot(a[0], a[1]);
export const dist = (a: P2, b: P2): number => Math.hypot(a[0] - b[0], a[1] - b[1]);
export const mid = (a: P2, b: P2): P2 => [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
export const unit = (a: P2): P2 => (len(a) < 1e-12 ? [1, 0] : [a[0] / len(a), a[1] / len(a)]);
export const angleAt = (c: P2, p: P2): number => Math.atan2(p[1] - c[1], p[0] - c[0]);
export const onCircle = (c: P2, r: number, angle: number): P2 => [c[0] + r * Math.cos(angle), c[1] + r * Math.sin(angle)];
/** Counter-clockwise from one angle to the other, more than 0 and at most a full turn. */
export const sweep = (from: number, to: number): number => {
  const d = (to - from) % (2 * Math.PI);
  return d <= 1e-12 ? d + 2 * Math.PI : d;
};

/** The circle through three points; null when they are in line. */
export function circleThrough(a: P2, b: P2, c: P2): { center: P2; radius: number } | null {
  const ab = sub(b, a);
  const ac = sub(c, a);
  const d = 2 * cross(ab, ac);
  if (Math.abs(d) < 1e-9 * (len(ab) * len(ac) + 1e-9)) return null;
  const [x, y] = [(ac[1] * dot(ab, ab) - ab[1] * dot(ac, ac)) / d, (ab[0] * dot(ac, ac) - ac[0] * dot(ab, ab)) / d];
  return { center: [a[0] + x, a[1] + y], radius: Math.hypot(x, y) };
}

/** Points along an arc, both ends with them. */
export function arcPoints(center: P2, radius: number, from: number, by: number): P2[] {
  const n = Math.max(2, Math.ceil(Math.abs(by) / (Math.PI / 32)));
  return Array.from({ length: n + 1 }, (_, i) => onCircle(center, radius, from + (by * i) / n));
}

/** How many of the rising `knots` are not over `t`. */
export function firstOver(knots: readonly number[], t: number): number {
  let [low, high] = [0, knots.length];
  while (low < high) {
    const mid = (low + high) >> 1;
    if (knots[mid]! <= t) low = mid + 1;
    else high = mid;
  }
  return low;
}

/** A point of a B-spline (de Boor), between the knots `k` and `k + 1`, for drawing it. */
export function splinePoint(degree: number, knots: readonly number[], points: readonly P2[], weights: readonly number[] | undefined, t: number, k = Math.min(points.length, Math.max(degree + 1, firstOver(knots, t))) - 1): P2 {
  const d = Array.from({ length: degree + 1 }, (_, j) => {
    const i = j + k - degree;
    const w = weights?.[i] ?? 1;
    return [points[i]![0] * w, points[i]![1] * w, w] as [number, number, number];
  });
  for (let r = 1; r <= degree; r++)
    for (let j = degree; j >= r; j--) {
      const i = j + k - degree;
      const span = knots[i + degree - r + 1]! - knots[i]!;
      const a = span === 0 ? 0 : (t - knots[i]!) / span;
      for (const c of [0, 1, 2] as const) d[j]![c] = (1 - a) * d[j - 1]![c] + a * d[j]![c];
    }
  const [x, y, w] = d[degree]!;
  return [x / w, y / w];
}

export function curvePoints(c: Curve): P2[] {
  switch (c.type) {
    case "line":
      return [c.from, c.to];
    case "circle":
      return arcPoints(c.center, c.radius, 0, 2 * Math.PI);
    case "arc": {
      const [a, b] = [angleAt(c.center, c.from), angleAt(c.center, c.to)];
      return arcPoints(c.center, c.radius, a, c.ccw ? sweep(a, b) : -sweep(b, a));
    }
    case "spline": {
      const [a, b] = [c.knots[c.degree]!, c.knots[c.points.length]!];
      const n = Math.min(400, 16 * c.points.length);
      return Array.from({ length: n + 1 }, (_, i) => splinePoint(c.degree, c.knots, c.points as readonly P2[], c.weights, a + ((b - a) * i) / n));
    }
  }
}

/** An ellipse by its centre, one end of its long axis and half its short one. */
export function ellipsePoints(c: P2, major: P2, minor: number): P2[] {
  const u = sub(major, c);
  const v: P2 = [-unit(u)[1] * minor, unit(u)[0] * minor];
  return Array.from({ length: 65 }, (_, i) => {
    const a = (2 * Math.PI * i) / 64;
    return add(add(c, u, Math.cos(a)), v, Math.sin(a));
  });
}

export type Geometry = ReadonlyMap<string, Geo>;

/** Everything there is to point at. `s` moves it to where the solver, or a drag, has put it. */
export function geometryOf(fields: SketchFields, s: Pick<Solved, "points" | "radii" | "drawn" | "turned"> | null): Geometry {
  const out = new Map<string, Geo>([
    [ORIGIN, { id: ORIGIN, kind: "point", at: [0, 0], construction: true, builtIn: true }],
    [X_AXIS, { id: X_AXIS, kind: "line", a: [0, 0], b: [1, 0], construction: true, builtIn: true }],
    [Y_AXIS, { id: Y_AXIS, kind: "line", a: [0, 0], b: [0, 1], construction: true, builtIn: true }],
  ]);
  const at = new Map<string, P2>(fields.entities.flatMap((e) => (e.type === "point" && typeof e.at === "object" ? [[e.id, e.at] as const] : [])));
  for (const [id, p] of Object.entries(s?.points ?? {})) if (p !== undefined) at.set(id, p);
  const turned = new Set(s?.turned ?? []);
  for (const e of fields.entities) {
    const g = geo(e, at, s?.radii?.[e.id], s?.drawn?.[e.id], turned.has(e.id));
    if (g !== null) out.set(e.id, g);
  }
  // The ends and middles of what is projected are points of their own.
  for (const [id, p] of at) if (id.includes(".")) out.set(id, { id, kind: "point", at: p, construction: true });
  return out;
}

function geo(e: Entity, at: ReadonlyMap<string, P2>, radius: number | undefined, drawn: readonly Curve[] | undefined, turned: boolean): Geo | null {
  const base = { id: e.id, construction: e.construction === true };
  const p = (id: string | undefined): P2 | undefined => (id === undefined ? undefined : at.get(id));
  if (e.type === "point") return at.has(e.id) ? { ...base, kind: "point", at: at.get(e.id)! } : null;
  const [a, b, c] = [p(turned ? e.end : e.start), p(turned ? e.start : e.end), p(e.center)];
  if (e.type === "line") return a && b ? { ...base, kind: "line", a, b } : null;
  if (e.type === "circle") return c ? { ...base, kind: "circle", center: c, radius: radius ?? e.radius ?? 0 } : null;
  if (e.type === "arc") return a && b && c ? { ...base, kind: "arc", center: c, radius: (dist(a, c) + dist(b, c)) / 2, a, b } : null;
  const major = p(e.major);
  if (e.type === "ellipse" && c && major) {
    const minor = radius ?? Number(e["minor_radius"] ?? 0);
    const u = unit(sub(major, c));
    return { ...base, kind: "path", of: e.type, runs: [ellipsePoints(c, major, minor)], short: [c, add(c, [-u[1], u[0]], minor)] };
  }
  if (e.type === "spline") {
    const through = (e.through ?? []).map(p);
    return through.length < 2 || through.includes(undefined) ? null : { ...base, kind: "path", of: e.type, runs: [splineRun(through as P2[], e["closed"] === true)] };
  }
  if (drawn === undefined) return null;
  const outline = e.type === "projected" && (e["from"] as { face?: string } | undefined)?.face !== undefined;
  const [only] = drawn;
  // An edge that is projected is a line or a round one like any other, for what is put on it.
  if (e.type === "projected" && !outline && drawn.length === 1 && only !== undefined && only.type !== "spline") {
    if (only.type === "line") return { ...base, kind: "line", a: only.from as P2, b: only.to as P2 };
    if (only.type === "circle") return { ...base, kind: "circle", center: only.center as P2, radius: only.radius };
    const [from, to] = [only.from as P2, only.to as P2];
    return { ...base, kind: "arc", center: only.center as P2, radius: only.radius, a: only.ccw ? from : to, b: only.ccw ? to : from };
  }
  return { ...base, kind: "path", of: e.type, runs: drawn.map(curvePoints), ...(outline || e.type === "text" ? { whole: true } : {}) };
}

/** Lines to draw a curve by. */
export function runsOf(g: Geo): readonly (readonly P2[])[] {
  switch (g.kind) {
    case "point":
      return [];
    case "line":
      return [[g.a, g.b]];
    case "circle":
      return [arcPoints(g.center, g.radius, 0, 2 * Math.PI)];
    case "arc": {
      const from = angleAt(g.center, g.a);
      return [arcPoints(g.center, g.radius, from, sweep(from, angleAt(g.center, g.b)))];
    }
    case "path":
      return g.runs;
  }
}

/** The nearest place on a line that goes on for ever. */
export const footOn = (p: P2, a: P2, b: P2): P2 => {
  const u = unit(sub(b, a));
  return add(a, u, dot(sub(p, a), u));
};

function nearestOnRun(p: P2, run: readonly P2[]): P2 {
  let best = run[0] ?? p;
  for (let i = 1; i < run.length; i++) {
    const [a, b] = [run[i - 1]!, run[i]!];
    const d = sub(b, a);
    const t = dot(d, d) === 0 ? 0 : Math.max(0, Math.min(1, dot(sub(p, a), d) / dot(d, d)));
    const q = add(a, d, t);
    if (dist(p, q) < dist(p, best)) best = q;
  }
  return best;
}

/** The nearest place on it. */
export function nearestOn(g: Geo, p: P2): P2 {
  if (g.kind === "point") return g.at;
  if (g.kind === "line") return g.builtIn === true ? footOn(p, g.a, g.b) : nearestOnRun(p, [g.a, g.b]);
  if (g.kind === "path") return g.runs.map((r) => nearestOnRun(p, r)).toSorted((a, b) => dist(a, p) - dist(b, p))[0] ?? p;
  const angle = angleAt(g.center, p);
  const on = onCircle(g.center, g.radius, angle);
  if (g.kind === "circle") return on;
  const from = angleAt(g.center, g.a);
  if (sweep(from, angle) <= sweep(from, angleAt(g.center, g.b)) || dist(on, g.a) < 1e-9) return on;
  return dist(p, g.a) < dist(p, g.b) ? g.a : g.b;
}

/** What is within `reach` of a place, nearest first. A point comes before the curves that go through it, one that is drawn before the origin it is on, and the axes last. */
export function hits(all: Geometry, p: P2, reach: number): Geo[] {
  const rank = (g: Geo): number => (g.kind === "point" ? 0 : g.builtIn === true ? 2 : 1);
  return [...all.values()]
    .map((g) => ({ g, d: dist(p, nearestOn(g, p)) }))
    .filter(({ g, d }) => d <= (g.kind === "point" ? reach * 1.4 : reach))
    .toSorted((a, b) => rank(a.g) - rank(b.g) || a.d - b.d + (Number(a.g.builtIn === true) - Number(b.g.builtIn === true)) * reach * 1e-3)
    .map(({ g }) => g);
}

/** What a dragged box takes: all that is wholly inside, or all that it touches. */
export function boxed(all: Geometry, a: P2, b: P2, mode: "inside" | "touch"): string[] {
  const [x0, x1, y0, y1] = [Math.min(a[0], b[0]), Math.max(a[0], b[0]), Math.min(a[1], b[1]), Math.max(a[1], b[1])];
  const inside = (p: P2): boolean => p[0] >= x0 && p[0] <= x1 && p[1] >= y0 && p[1] <= y1;
  return [...all.values()].flatMap((g) => {
    if (g.builtIn === true) return [];
    const points: P2[] = g.kind === "point" ? [g.at] : runsOf(g).flatMap((r) => r.flatMap((p, i) => (i === 0 ? [p] : Array.from({ length: 24 }, (_, k) => add(r[i - 1]!, sub(p, r[i - 1]!), (k + 1) / 24)))));
    return (mode === "inside" ? points.length > 0 && points.every(inside) : points.some(inside)) ? [g.id] : [];
  });
}

/** The box around what is drawn; null when nothing is. */
export function extent(all: Geometry): { min: P2; max: P2 } | null {
  const points = [...all.values()].flatMap((g) => (g.builtIn === true ? [] : g.kind === "point" ? [g.at] : runsOf(g).flat()));
  if (points.length === 0) return null;
  const by = (k: 0 | 1, f: (...n: number[]) => number): number => points.reduce((m, p) => f(m, p[k]), points[0]![k]);
  return { min: [by(0, Math.min), by(1, Math.min)], max: [by(0, Math.max), by(1, Math.max)] };
}

/** Where two lines that go on for ever meet; null when they run the same way. */
export function meet(a: P2, b: P2, c: P2, d: P2): P2 | null {
  const [u, v] = [sub(b, a), sub(d, c)];
  const k = cross(u, v);
  return Math.abs(k) < 1e-9 * (len(u) * len(v) + 1e-12) ? null : add(a, u, cross(sub(c, a), v) / k);
}
