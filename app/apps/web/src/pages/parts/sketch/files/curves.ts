/**
 * The curves of a drawing that comes from a file, before they are in a sketch:
 * only what a sketch can hold. A curve it cannot (a piece of an ellipse, a
 * Bézier, a NURBS) becomes an arc where it is one, else a spline through as
 * many of its points as keep it within `NEAR` of what the file has. By the
 * same rules as the session reads a file for an agent
 * (`crates/rw-project/src/linework/`).
 */
import { angleAt, cross, dist, dot, len, onCircle, sub, sweep, circleThrough } from "../geom.ts";
import { Draft, pointsOf, type P2, type SketchFields } from "../model.ts";
import { cubicAt, splineThrough, type Cubic } from "../spline.ts";

export type FileCurve =
  | { readonly type: "line"; readonly a: P2; readonly b: P2 }
  | { readonly type: "circle"; readonly center: P2; readonly radius: number }
  /** Counter-clockwise from `a` to `b`. */
  | { readonly type: "arc"; readonly center: P2; readonly a: P2; readonly b: P2 }
  /** `major` is an end of one axis; `minor` half of the other. */
  | { readonly type: "ellipse"; readonly center: P2; readonly major: P2; readonly minor: number }
  | { readonly type: "spline"; readonly through: readonly P2[]; readonly closed: boolean };

export interface FileDrawing {
  readonly curves: readonly FileCurve[];
  /** What a length of 1 in the file is, in mm; null when the file does not say. */
  readonly unit: number | null;
  /** The furthest a curve is from the file's, in the file's lengths; 0 when every one is as it is there. */
  readonly off: number;
  /** What of the file is not in it, in words. */
  readonly left: readonly string[];
}

/** [a c e; b d f], as SVG writes it. */
export type Affine = readonly [number, number, number, number, number, number];
export const STAY: Affine = [1, 0, 0, 1, 0, 0];
export const on = (m: Affine, [x, y]: P2): P2 => [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]];
/** First `b`, then `a`. */
export const after = (a: Affine, b: Affine): Affine => [a[0] * b[0] + a[2] * b[1], a[1] * b[0] + a[3] * b[1], a[0] * b[2] + a[2] * b[3], a[1] * b[2] + a[3] * b[3], ...on(a, [b[4], b[5]])];

/** How near a spline keeps to the curve it stands for, in mm, and as part of the size of the curve where that is less. */
const NEAR = 0.01;
const OF_SIZE = 3e-4;
/** A Bézier this near to an arc of a quarter turn or more, as part of its radius, was drawn as one: the usual quarter of a circle is 2.7e-4 off. It goes down with the sixth power of the angle. */
const ROUND = 5e-4;
/** A Bézier this near to an arc, as part of its size, can be one too (and within `NEAR`): a few degrees in a file with few decimals. */
const LOOSE = 1e-3;
/** Two stretches that meet at less than this go on smoothly (the sine of the angle). */
const SMOOTH = 0.01;

/** The most curves a sketch takes from a file: more is a map or a scan, which no solver moves and nobody draws on. */
export const MOST = 1500;
/** The most places all splines together go through. */
const MOST_POINTS = 6000;
/** The most things of a file that are looked at, those of a block counted each time it is placed. */
const MOST_LOOKS = 1_000_000;
const count = (n: number): string => n.toLocaleString("en-US");

/** More than one of it: "copies of a symbol", "hatches". */
function several(what: string): string {
  const [thing = what, ...of] = what.split(" of ");
  const many = /[^aeiou]y$/.test(thing) ? `${thing.slice(0, -1)}ies` : /(s|x|ch|sh)$/.test(thing) ? `${thing}es` : `${thing}s`;
  return [many, ...of].join(" of ");
}

/** Collects the curves of a file. Every length is the file's; one of them is `mm` long. */
export class Pen {
  readonly curves: FileCurve[] = [];
  off = 0;
  private points = 0;
  private looks = 0;
  constructor(private readonly mm = 1) {}

  /** What comes next has `n` numbers to read: one thing can hold all of a file, and a block can be placed without end. */
  weigh(n: number): void {
    this.looks += n / 8;
  }
  /** Asked before each thing of the file, so that one that says it has a thousand million copies of something is not waited for; and when all is `read`, where the curves are counted by whoever asked for them. */
  look(read = false): void {
    this.looks += 1;
    const most = !read && this.curves.length > MOST ? `more than ${count(MOST)} curves` : this.points > MOST_POINTS ? `freeform curves through more than ${count(MOST_POINTS)} points` : this.looks > MOST_LOOKS ? `more than ${count(MOST_LOOKS)} things in it` : null;
    if (most !== null) throw new Error(`It has ${most}, and a sketch takes no more than that. Bring in a part of it.`);
  }
  /** Asked before `n` more places are worked out; `look` refuses the file afterwards. */
  private tooMany(n: number): boolean {
    if (this.points + n <= MOST_POINTS) return false;
    this.points = MOST_POINTS + 1;
    return true;
  }
  private readonly missed = new Map<string, number>();
  /** Something a sketch cannot take, by what a person calls one of it. */
  leave(what: string): void {
    this.missed.set(what, (this.missed.get(what) ?? 0) + 1);
  }
  left(): string[] {
    return [...this.missed].map(([what, n]) => `${n} ${n === 1 ? what : several(what)}`);
  }

  line(a: P2, b: P2): void {
    if (dist(a, b) > 1e-9 * (len(a) + len(b) + 1)) this.curves.push({ type: "line", a, b });
  }
  run(points: readonly P2[], closed = false): void {
    points.forEach((p, i) => i > 0 && this.line(points[i - 1]!, p));
    if (closed && points.length > 2) this.line(points.at(-1)!, points[0]!);
  }

  /**
   * About `center` with the half axes `u` and `v`, from one angle to another
   * against the clock as `u` to `v` goes. By the transform that is in force it
   * can be a circle or an ellipse, whichever it was.
   */
  round(m: Affine, center: P2, u: P2, v: P2, from = 0, by = 2 * Math.PI): void {
    const c = on(m, center);
    const linear: Affine = [m[0], m[1], m[2], m[3], 0, 0];
    const [p, q] = axes(on(linear, u), on(linear, v));
    const whole = Math.abs(Math.abs(by) - 2 * Math.PI) < 1e-9;
    const at = (t: number): P2 => on(m, [center[0] + u[0] * Math.cos(t) + v[0] * Math.sin(t), center[1] + u[1] * Math.cos(t) + v[1] * Math.sin(t)]);
    const [a, b] = [len(p), len(q)];
    if (!Number.isFinite(a + b + len(c))) return;
    if (a < 1e-12 || b < 1e-12) return this.line(at(from), at(from + by));
    const circle = Math.abs(a - b) <= 1e-6 * Math.max(a, b);
    if (circle && whole) this.curves.push({ type: "circle", center: c, radius: (a + b) / 2 });
    else if (whole) this.curves.push({ type: "ellipse", center: c, major: [c[0] + p[0], c[1] + p[1]], minor: b });
    else if (circle) {
      const [s, mid, e] = [at(from), at(from + by / 2), at(from + by)];
      const left = cross(sub(mid, s), sub(e, s)) > 0;
      this.curves.push({ type: "arc", center: c, a: left ? s : e, b: left ? e : s });
    } else this.smooth([(t) => at(from + by * t)]);
  }

  /** Smooth stretches one after another, each over 0 to 1: they become one spline. */
  smooth(stretches: readonly ((t: number) => P2)[]): void {
    if (stretches.length === 0 || this.tooMany(2 * stretches.length)) return;
    const first = stretches[0]!(0);
    const last = stretches.at(-1)!(1);
    const [out, back] = [sub(stretches[0]!(1e-4), first), sub(last, stretches.at(-1)!(1 - 1e-4))];
    const closed = stretches.length > 1 && dist(first, last) < 1e-9 * (len(first) + 1) && dot(out, back) > 0 && Math.abs(cross(out, back)) < SMOOTH * len(out) * len(back);
    const size = Math.max(...stretches.flatMap((f) => [0.25, 0.5, 0.75, 1].map((t) => dist(f(t), first))));
    if (!(size >= 1e-12 && size < Infinity)) return;
    const near = Math.min(NEAR / this.mm, OF_SIZE * size);
    // Every stretch is cut finer until the spline keeps to it.
    const cuts = stretches.map(() => 2);
    for (;;) {
      // A spline runs out straight at a free end, and more places just there keep it from cutting across the curve.
      const places = stretches.map((_, i) => {
        const [starts, ends] = [!closed && i === 0, !closed && i === stretches.length - 1];
        const n = cuts[i]!;
        const even = Array.from({ length: n + 1 }, (_, k) => k / n);
        return [0, ...(starts ? [0.12 / n, 0.45 / n] : []), ...even.slice(1, -1), ...(ends ? [1 - 0.45 / n, 1 - 0.12 / n] : []), 1];
      });
      const through = [...stretches.flatMap((f, i) => places[i]!.slice(0, -1).map(f)), ...(closed ? [] : [last])];
      if (this.tooMany(through.length)) return;
      const made = splineThrough(through, closed);
      let [off, j, finer] = [0, 0, false];
      // Half way between two points it is about as far off as it gets.
      stretches.forEach((f, i) => {
        let here = 0;
        for (const [k, from] of places[i]!.slice(0, -1).entries()) {
          const by = places[i]![k + 1]! - from;
          for (const t of [0.3, 0.5, 0.7]) here = Math.max(here, nearTo(made[j]!, f(from + by * t), t));
          j++;
        }
        const n = cuts[i]!;
        if (here > near && n < 64) [cuts[i], finer] = [Math.ceil(n * 1.3), true];
        off = Math.max(off, here);
      });
      if (finer) continue;
      this.points += through.length;
      this.off = Math.max(this.off, off);
      this.curves.push({ type: "spline", through, closed });
      return;
    }
  }

  /** Through the places a file gives, as it says. */
  spline(through: readonly P2[]): void {
    this.points += through.length;
    this.curves.push({ type: "spline", through, closed: false });
  }

  /** Béziers end to end: straight ones as lines, those of a circle as arcs, and the others as splines that stop only at a corner. */
  beziers(all: readonly Cubic[]): void {
    let run: Cubic[] = [];
    type Going = Round & { a: P2; b: P2 };
    let arc: Going | null = null;
    const end = (): void => {
      if (run.length > 0) this.smooth(run.map((c) => (t: number) => cubicAt(c, t)));
      run = [];
      if (arc !== null) {
        if (arc.by > 2 * Math.PI - 1e-3) this.curves.push({ type: "circle", center: arc.center, radius: arc.radius });
        else this.curves.push({ type: "arc", center: arc.center, a: arc.left ? arc.a : arc.b, b: arc.left ? arc.b : arc.a });
      }
      arc = null;
    };
    for (const c of all) {
      if (!c.every((p) => Number.isFinite(len(p)))) continue;
      const chord = sub(c[3], c[0]);
      const l = len(chord);
      const bow = Math.max(...[c[1], c[2]].map((p) => (l < 1e-12 ? dist(p, c[0]) : Math.abs(cross(chord, sub(p, c[0]))) / l)));
      if (bow <= 1e-6 * Math.max(l, bow)) {
        end();
        this.line(c[0], c[3]);
        continue;
      }
      const round = roundOf(c, NEAR / this.mm);
      if (round !== null) {
        this.off = Math.max(this.off, round.off);
        // It has to lie on the arc it goes on with, as near as on its own.
        const on = arc as Going | null;
        if (on !== null && on.left === round.left && dist(on.b, c[0]) < 1e-6 * round.radius && on.by + round.by < 2 * Math.PI + 1e-3 && offRound(c, on) <= 2 * round.may) arc = { ...on, b: c[3], by: on.by + round.by };
        else {
          end();
          arc = { ...round, a: c[0], b: c[3] };
        }
        continue;
      }
      const before = run.at(-1);
      if (arc !== null || (before !== undefined && corner(before, c))) end();
      run.push(c);
    }
    end();
  }
}

const slope = (c: Cubic, at: 0 | 1): P2 => {
  const [p, q] = at === 0 ? [c[0], [c[1], c[2], c[3]]] : [c[3], [c[2], c[1], c[0]]];
  const other = q.find((x) => dist(x, p) > 1e-9 * (len(p) + 1)) ?? p;
  return at === 0 ? sub(other, p) : sub(p, other);
};
const corner = (a: Cubic, b: Cubic): boolean => {
  const [u, v] = [slope(a, 1), slope(b, 0)];
  return dist(a[3], b[0]) > 1e-6 * (len(a[3]) + 1) || dot(u, v) <= 0 || Math.abs(cross(u, v)) > SMOOTH * len(u) * len(v);
};

/** How far a place is from a stretch, near `t` of it. */
function nearTo(c: Cubic, p: P2, t: number): number {
  let [a, b] = [Math.max(0, t - 0.3), Math.min(1, t + 0.3)];
  for (let i = 0; i < 24; i++) {
    const [s, e] = [a + (b - a) / 3, b - (b - a) / 3];
    if (dist(cubicAt(c, s), p) < dist(cubicAt(c, e), p)) b = e;
    else a = s;
  }
  return dist(cubicAt(c, (a + b) / 2), p);
}

interface Round {
  readonly center: P2;
  readonly radius: number;
  /** It turns left on its way. */
  readonly left: boolean;
  readonly by: number;
  readonly off: number;
  /** How far off it could be. */
  readonly may: number;
}

const offRound = (c: Cubic, { center, radius }: Pick<Round, "center" | "radius">): number => Math.max(...[0.1, 0.2, 0.3, 0.5, 0.7, 0.8, 0.9, 1].map((t) => Math.abs(dist(cubicAt(c, t), center) - radius)));

/** The arc a Bézier was drawn for; null when it was drawn for none. A gently bent curve is none, though an arc of a large enough radius comes near. */
function roundOf(c: Cubic, near: number): Round | null {
  const chord = sub(c[3], c[0]);
  // One way and then the other.
  if (cross(chord, sub(c[1], c[0])) * cross(chord, sub(c[2], c[0])) < 0) return null;
  const mid = cubicAt(c, 0.5);
  const is = circleThrough(c[0], mid, c[3]);
  if (is === null) return null;
  const left = cross(sub(mid, c[0]), chord) > 0;
  const [from, to] = [angleAt(is.center, c[0]), angleAt(is.center, c[3])];
  const by = left ? sweep(from, to) : sweep(to, from);
  const size = Math.max(dist(mid, c[0]), len(chord));
  const may = Math.max(ROUND * is.radius * Math.min(1, by / (Math.PI / 2)) ** 6, Math.min(near, LOOSE * size));
  const off = offRound(c, is);
  return off > may ? null : { ...is, left, by, off, may };
}

/** The half axes, square to each other, of the ellipse that `u` and `v` are any two paired half diameters of. */
function axes(u: P2, v: P2): [P2, P2] {
  const t = Math.atan2(2 * dot(u, v), dot(u, u) - dot(v, v)) / 2;
  const at = (a: number): P2 => [u[0] * Math.cos(a) + v[0] * Math.sin(a), u[1] * Math.cos(a) + v[1] * Math.sin(a)];
  return [at(t), at(t + Math.PI / 2)];
}

// ---- into the sketch ----------------------------------------------------------------

/** Ends this near (mm) are one point. */
const SAME = 1e-3;

export const moved = (c: FileCurve, k: number, by: P2): FileCurve => {
  const p = ([x, y]: P2): P2 => [k * x + by[0], k * y + by[1]];
  switch (c.type) {
    case "line":
      return { ...c, a: p(c.a), b: p(c.b) };
    case "circle":
      return { ...c, center: p(c.center), radius: k * c.radius };
    case "arc":
      return { ...c, center: p(c.center), a: p(c.a), b: p(c.b) };
    case "ellipse":
      return { ...c, center: p(c.center), major: p(c.major), minor: k * c.minor };
    case "spline":
      return { ...c, through: c.through.map(p) };
  }
};

/** Points along it, for a picture and for how large it is. */
export function runOf(c: FileCurve): P2[] {
  const turn = (center: P2, r: number, from: number, by: number): P2[] => Array.from({ length: 49 }, (_, i) => onCircle(center, r, from + (by * i) / 48));
  switch (c.type) {
    case "line":
      return [c.a, c.b];
    case "circle":
      return turn(c.center, c.radius, 0, 2 * Math.PI);
    case "arc":
      return turn(c.center, dist(c.center, c.a), angleAt(c.center, c.a), sweep(angleAt(c.center, c.a), angleAt(c.center, c.b)));
    case "ellipse": {
      const u = sub(c.major, c.center);
      const v: P2 = [(-u[1] * c.minor) / len(u), (u[0] * c.minor) / len(u)];
      return turn([0, 0], 1, 0, 2 * Math.PI).map(([x, y]) => [c.center[0] + u[0] * x + v[0] * y, c.center[1] + u[1] * x + v[1] * y]);
    }
    case "spline":
      return splineThrough(c.through, c.closed).flatMap((b, i) => [...(i === 0 ? [b[0]] : []), cubicAt(b, 1 / 3), cubicAt(b, 2 / 3), b[3]]);
  }
}

export function boxOf(curves: readonly FileCurve[]): { min: P2; max: P2 } | null {
  let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
  for (const c of curves)
    for (const [x, y] of runOf(c)) {
      [x0, x1] = [Math.min(x0, x), Math.max(x1, x)];
      [y0, y1] = [Math.min(y0, y), Math.max(y1, y)];
    }
  return x0 > x1 ? null : { min: [x0, y0], max: [x1, y1] };
}

/** Draws them, in mm. Nothing is constrained; ends that meet are one point, so an outline is closed. What lies twice in one place is drawn once, and `small` are those there is nothing to see of. */
export function drawIn(fields: SketchFields, curves: readonly FileCurve[], construction: boolean): { fields: SketchFields; small: number } {
  const draft = new Draft(fields);
  let small = 0;
  const cells = new Map<string, { id: string; at: P2 }[]>();
  const cell = (x: number, y: number): string => `${x} ${y}`;
  const point = (p: P2): string => {
    const [x, y] = [Math.floor(p[0] / SAME), Math.floor(p[1] / SAME)];
    for (let i = x - 1; i <= x + 1; i++) for (let j = y - 1; j <= y + 1; j++) for (const q of cells.get(cell(i, j)) ?? []) if (dist(q.at, p) < SAME) return q.id;
    const id = draft.point(p);
    cells.set(cell(x, y), [...(cells.get(cell(x, y)) ?? []), { id, at: p }]);
    return id;
  };
  const seen = new Set<string>();
  const once = (...what: (string | number)[]): boolean => {
    const key = what.map((x) => (typeof x === "number" ? Math.round(x / SAME) : x)).join(" ");
    return !seen.has(key) && seen.add(key) !== undefined;
  };
  const circle = (center: P2, radius: number): void => {
    if (radius < SAME) return void small++;
    const m = point(center);
    if (once("c", m, radius)) draft.circle(m, radius, construction);
  };
  for (const c of curves) {
    switch (c.type) {
      case "line": {
        const [a, b] = [point(c.a), point(c.b)];
        if (a === b) small++;
        else if (once("l", ...[a, b].toSorted())) draft.line(a, b, construction);
        break;
      }
      case "circle":
        circle(c.center, c.radius);
        break;
      case "arc": {
        const [m, a, b] = [point(c.center), point(c.a), point(c.b)];
        if (a === m || b === m) small++;
        else if (a === b) {
          // All the way round, or hardly begun.
          if (sweep(angleAt(c.center, c.a), angleAt(c.center, c.b)) > Math.PI) circle(c.center, dist(c.center, c.a));
          else small++;
        } else if (once("a", m, a, b)) draft.arc(m, a, b, construction);
        break;
      }
      case "ellipse": {
        const [m, e] = [point(c.center), point(c.major)];
        if (m === e || c.minor < SAME) small++;
        else if (once("e", m, e, c.minor)) draft.ellipse(m, e, c.minor, construction);
        break;
      }
      case "spline": {
        const ids = c.through.map(point).filter((id, i, all) => id !== all[i - 1]);
        // A loop that is not smooth where it closes ends on the point it starts at.
        if (new Set(ids).size < 2) small++;
        else if (once("b", ...ids)) draft.spline(ids, c.closed, construction);
      }
    }
  }
  // No point stays that no curve came to use.
  const [added, used] = [new Set(draft.added), new Set(draft.fields.entities.flatMap(pointsOf))];
  return { fields: { ...draft.fields, entities: draft.fields.entities.filter((e) => e.type !== "point" || !added.has(e.id) || used.has(e.id)) }, small };
}
