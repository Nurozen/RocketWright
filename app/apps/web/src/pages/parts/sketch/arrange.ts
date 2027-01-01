/**
 * Where the numbers, the marks of the constraints and an open field stand on
 * the sheet. Each has its places about what it belongs to, in the order they
 * are wanted; it takes the first that hits nothing, and where all of them hit
 * something, the one that hits least. In mm; `gap` is one pixel. Pure.
 */
import { ARROW, linesOf, measure, type DimensionLines } from "./dims.ts";
import { add, angleAt, cross, dist, dot, mid, onCircle, runsOf, sub, sweep, unit, type Geo, type Geometry } from "./geom.ts";
import type { Dimension, P2 } from "./model.ts";

export interface Seg {
  readonly a: P2;
  readonly b: P2;
}

/** A rectangle by its middle and its half sizes. */
export interface Box {
  readonly at: P2;
  readonly half: P2;
}

/** A number on a dimension: how wide its chip is, and where a person put it, if one did. */
export interface Chip {
  readonly d: Pick<Dimension, "id" | "type" | "of" | "along" | "supplement">;
  readonly w: number;
  readonly put?: P2;
}

/** What has to fit in and around the drawing. */
export interface Room {
  readonly all: Geometry;
  readonly gap: number;
  /** What the canvas shows, and what stands over it. */
  readonly view: Box | null;
  readonly covered: readonly Box[];
  /** The straight edges of the part that is seen behind the drawing. */
  readonly behind?: readonly Seg[] | undefined;
}

/** The height of a number's chip, half the side of a mark, and how far what is measured is from its line (px). */
export const CHIP_H = 24;
const MARK = 12;
const OFF = 26;

/** What a place costs for each thing it hits. Less than 1 is only an order among places that hit nothing. */
const HIT = { box: 6, curve: 3, point: 2, line: 3, out: 5, crossing: 1, witness: 0.3, row: 4, hidden: 0.3, lies: 1.5, near: 0.25 } as const;
/** Nearer than this to an edge that it runs along, a line is read as that edge (px). */
const ALONG = 8;
/** A mark that has this much room on every side but its thing's is read with nothing but its own thing (px). */
const CLEAR = 9;

interface Curve {
  readonly id: string;
  readonly min: P2;
  readonly max: P2;
  readonly segs: readonly Seg[];
}
/** The measuring line of a dimension: nothing else like it should lie along it. */
interface Row extends Seg {
  readonly measures: boolean;
}

const overlap = (a: Box, b: Box): boolean => Math.abs(a.at[0] - b.at[0]) < a.half[0] + b.half[0] - 1e-9 && Math.abs(a.at[1] - b.at[1]) < a.half[1] + b.half[1] - 1e-9;

/** Some of the line is inside the box (Liang and Barsky's clipping). */
export function through({ a, b }: Seg, { at, half }: Box): boolean {
  let [from, to] = [0, 1];
  for (const k of [0, 1] as const) {
    const [p, d] = [a[k] - at[k], b[k] - a[k]];
    if (Math.abs(d) < 1e-12) {
      if (Math.abs(p) >= half[k]) return false;
      continue;
    }
    const [s, t] = [(-half[k] - p) / d, (half[k] - p) / d];
    from = Math.max(from, Math.min(s, t));
    to = Math.min(to, Math.max(s, t));
    if (from >= to) return false;
  }
  return true;
}

/** They cross, and not only at an end of one. */
function crosses(p: Seg, q: Seg): boolean {
  const [u, v, w] = [sub(p.b, p.a), sub(q.b, q.a), sub(q.a, p.a)];
  const k = cross(u, v);
  if (Math.abs(k) < 1e-12) return false;
  const [s, t] = [cross(w, v) / k, cross(w, u) / k];
  return s > 1e-6 && s < 1 - 1e-6 && t > 1e-6 && t < 1 - 1e-6;
}

/** They run side by side for more than a touch, nearer to each other than `near`. */
function alongside(p: Seg, q: Seg, near: number): boolean {
  const u = unit(sub(p.b, p.a));
  const v = sub(q.b, q.a);
  if (Math.abs(cross(u, unit(v))) > 1e-3 || Math.abs(cross(u, sub(q.a, p.a))) > near) return false;
  const [from, to, s, t] = [dot(p.a, u), dot(p.b, u), dot(q.a, u), dot(q.b, u)];
  return Math.min(to, Math.max(s, t)) - Math.max(from, Math.min(s, t)) > near;
}

const curvesOf = (all: Geometry): Curve[] =>
  [...all.values()].flatMap((g) => {
    if (g.builtIn === true) return [];
    return runsOf(g).map((run): Curve => {
      const by = (k: 0 | 1, f: (a: number, b: number) => number) => run.reduce((m, p) => f(m, p[k]), run[0]![k]);
      return { id: g.id, min: [by(0, Math.min), by(1, Math.min)], max: [by(0, Math.max), by(1, Math.max)], segs: run.slice(1).map((b, i) => ({ a: run[i]!, b })) };
    });
  });

const polyline = (run: readonly P2[]): Seg[] => run.slice(1).map((b, i) => ({ a: run[i]!, b }));

/** What is on the sheet by now. */
class Taken {
  private readonly curves: readonly Curve[];
  private readonly points: readonly P2[];
  readonly boxes: Box[] = [];
  readonly rows: Row[] = [];
  constructor(private readonly room: Room) {
    this.curves = curvesOf(room.all);
    this.points = [...room.all.values()].flatMap((g) => (g.kind === "point" && !g.id.includes(".") && (g.builtIn !== true || g.id === "origin") ? [g.at] : []));
  }

  /** What a box would stand on. `own` is the curve it belongs to, which it may touch. */
  hits(box: Box, own?: string): number {
    const { view, covered, gap } = this.room;
    let n = 0;
    for (const b of this.boxes) if (overlap(box, b)) n += HIT.box;
    for (const b of covered) if (overlap(box, b)) n += HIT.out;
    if (view !== null && [0, 1].some((k) => Math.abs(box.at[k]! - view.at[k]!) + box.half[k]! > view.half[k]!)) n += HIT.out;
    for (const r of this.rows) if (through(r, box)) n += HIT.line;
    for (const p of this.points) if (overlap(box, { at: p, half: [2 * gap, 2 * gap] })) n += HIT.point;
    for (const c of this.curves) {
      if (c.id === own || c.min[0] > box.at[0] + box.half[0] || c.max[0] < box.at[0] - box.half[0] || c.min[1] > box.at[1] + box.half[1] || c.max[1] < box.at[1] - box.half[1]) continue;
      if (c.segs.some((s) => through(s, box))) n += HIT.curve;
    }
    return n;
  }

  /** What the lines of a dimension would run through, or lie along. What it measures, `own`, they come from. */
  lines(lines: DimensionLines, own: readonly string[]): number {
    let n = 0;
    const line = polyline(lines.line);
    for (const b of this.room.covered) if (line.some((s) => through(s, b))) n += HIT.hidden;
    for (const s of [...line, ...lines.witness.map(([a, b]) => ({ a, b }))]) for (const b of this.boxes) if (through(s, b)) n += HIT.line;
    for (const c of this.curves) {
      if (own.includes(c.id)) continue;
      if (line.some((s) => c.segs.some((q) => crosses(s, q)))) n += HIT.crossing;
      if (lines.witness.some(([a, b]) => c.segs.some((q) => crosses({ a, b }, q)))) n += HIT.witness;
    }
    if (line.length !== 1) return n;
    const [s] = line as [Seg];
    const near = ALONG * this.room.gap;
    const lies = (q: Seg): boolean => alongside(s, q, near);
    if (this.curves.some((c) => !own.includes(c.id) && c.segs.some(lies)) || (this.room.behind ?? []).some(lies)) n += HIT.lies;
    const u = unit(sub(s.b, s.a));
    const [from, to] = [dot(s.a, u), dot(s.b, u)];
    for (const r of this.rows) {
      if (!r.measures || Math.abs(cross(u, unit(sub(r.b, r.a)))) > 1e-6 || Math.abs(cross(u, sub(r.a, s.a))) > 20 * this.room.gap) continue;
      const [p, q] = [dot(r.a, u), dot(r.b, u)];
      if (Math.min(p, q) < to && Math.max(p, q) > from) n += HIT.row;
    }
    return n;
  }

  /** Something else than its own thing, what goes on from that, and the other marks, is as near to a mark as could be meant. `away` is from its thing. */
  crowds(at: P2, away: P2, own: string, of: readonly Box[]): boolean {
    const { gap } = this.room;
    const back = (CLEAR / 2 - 1) * gap;
    const half = (k: 0 | 1): number => (MARK + CLEAR) * gap - back * Math.abs(away[k]);
    const box: Box = { at: add(at, away, back), half: [half(0), half(1)] };
    const meets = (g: Curve): boolean => g.segs.some((s) => through(s, box));
    return of.some((b) => overlap(box, b)) || this.rows.some((r) => through(r, box)) || this.curves.some((c) => c.id !== own && meets(c) && !this.joined(own, c));
  }

  /** One goes on from an end of the other. */
  private joined(id: string, c: Curve): boolean {
    const ends = ({ segs }: Curve): P2[] => (segs.length === 0 ? [] : [segs[0]!.a, segs.at(-1)!.b]);
    return this.curves.some((o) => o.id === id && ends(o).some((p) => ends(c).some((q) => dist(p, q) < this.room.gap)));
  }

  take(box: Box | null, lines: DimensionLines | null): void {
    if (box !== null) this.boxes.push(box);
    if (lines === null) return;
    this.rows.push(...polyline(lines.line).map((s) => ({ ...s, measures: true })), ...lines.witness.map(([a, b]) => ({ a, b, measures: false })));
  }
}

interface Place<T> {
  /** Names it among its thing's places, whatever the sheet's scale. */
  key: string;
  rank: number;
  at: T;
}

/** The cheapest of some places: the first that hits nothing. One that is held stays while it hits little more than its rank. */
function choose<T>(places: readonly Place<T>[], cost: (at: T) => number, held: string | undefined): Place<T> | null {
  const was = held === undefined ? undefined : places.find((p) => p.key === held);
  if (was !== undefined && cost(was.at) < 1) return was;
  let best: Place<T> | null = null;
  let least = Infinity;
  for (const p of places.toSorted((a, b) => a.rank - b.rank)) {
    if (p.rank >= least) break;
    const c = p.rank + cost(p.at);
    if (c < least) [best, least] = [p, c];
  }
  return best;
}

const DIAGONALS = [1, 3, -1, -3, 0, 2, -2, 4].map((k) => (k * Math.PI) / 4);

/** Where a number can be put, from the middle of what is measured. */
function offsets({ d, w }: Chip, all: Geometry, centre: P2, gap: number): Place<P2>[] {
  const flat = linesOf(d, all, [0, 0], gap);
  if (flat === null) return [];
  const g = all.get(d.of[0]!)!;
  if (flat.leader === true) {
    const c = g as Geo & { kind: "circle" | "arc" };
    const base = c.kind === "arc" ? angleAt(c.center, c.a) + sweep(angleAt(c.center, c.a), angleAt(c.center, c.b)) / 2 : 0;
    const turns = c.kind === "arc" ? [0, 0.4, -0.4, 0.8, -0.8] : DIAGONALS;
    return turns.flatMap((turn, i) => [0, 1, 2].map((row) => ({ key: `${i} ${row}`, rank: i * 0.03 + row * 0.1, at: onCircle([0, 0], c.radius + (OFF + row * 24) * gap, base + turn) })));
  }
  if (d.type === "angle") return [0, 1, 2, 3].map((row) => ({ key: `${row}`, rank: row * 0.1, at: [(34 + row * 24) * gap, 0] }));
  // With nothing between them, the line is level, upright or along what is measured, and the label stands on it.
  const [s, t] = [flat.arrows[0]!.at, flat.arrows[1]!.at];
  const middle = mid(s, t);
  const u = unit(sub(t, s));
  const size = dist(s, t);
  // Always to the right or up, so the same place has the same name whichever way round it was picked.
  const along: P2 = u[0] < -1e-9 || (Math.abs(u[0]) <= 1e-9 && u[1] < 0) ? [-u[0], -u[1]] : u;
  const normal: P2 = [-along[1], along[0]];
  const wide = (w * Math.abs(along[0]) + CHIP_H * Math.abs(along[1])) * gap;
  const ends = size / 2 + 16 * gap + wide / 2;
  // On the line where it has room between what it measures, else past one of the ends.
  const fits = (k: number): boolean => (k === 0 ? wide + 4 * gap <= size : Math.abs(k) * size + wide / 2 + ARROW * gap <= size / 2);
  const slides = [...[0, 0.2, -0.2, 0.35, -0.35].filter(fits).map((k) => k * size), ends, -ends];
  const away = dot(sub(middle, centre), normal) >= -1e-9 ? 1 : -1;
  return [1, -1].flatMap((side) =>
    [0, 1, 2, 3, 4, 5].flatMap((row) =>
      slides.map((slide, i) => ({
        key: `${side} ${row} ${Math.abs(slide) === ends ? Math.sign(slide) * 9 : i}`,
        // Outside the drawing before inside it, and a row further out before that.
        rank: (side === 1 ? 0 : 0.5) + row * 0.1 + i * 0.01,
        at: add([normal[0] * side * away * (OFF + row * 24) * gap, normal[1] * side * away * (OFF + row * 24) * gap], along, slide),
      })),
    ),
  );
}

const chipBox = (at: P2, w: number, gap: number): Box => ({ at, half: [(w * gap) / 2, (CHIP_H * gap) / 2] });

/** A mark, by what it is beside. */
export interface Beside {
  readonly id: string;
  readonly of: string;
  /** Which way is out of the drawing's middle. */
  readonly centre: P2;
}

/** How far the middle of a mark is from its thing, in a direction (px): `off` it, or against it. */
const touching = (dir: P2, off: number): number => MARK * (Math.abs(dir[0]) + Math.abs(dir[1])) + off;
/** Where a press still takes hold of a point, or of what is no larger than a mark. */
const BESIDE = 6;
/** With the line that is drawn between them. */
const AGAINST = 1.5;

interface Spot {
  at: P2;
  /** Out of what it belongs to. */
  away: P2;
}

interface Beam {
  /** Along it, and into the drawing: the dimensions stand outside it. */
  u: P2;
  into: P2;
  middle: P2;
  /** Without end for an axis (px). */
  long: number;
}

function beamOf(g: Geo & { kind: "line" }, centre: P2, gap: number): Beam {
  const u = unit(sub(g.b, g.a));
  const n: P2 = [-u[1], u[0]];
  // An axis has no middle of its own: it is beside the drawing's.
  const middle: P2 = g.builtIn === true ? add(g.a, u, dot(sub(centre, g.a), u)) : mid(g.a, g.b);
  return { u, into: dot(sub(middle, centre), n) > 0 ? [-n[0], -n[1]] : n, middle, long: g.builtIn === true ? Infinity : dist(g.a, g.b) / gap };
}

/** Where all the marks of a line can stand side by side against it. None for one too short to be taken hold of beside them. */
function abreast(g: Geo & { kind: "line" }, count: number, centre: P2, gap: number): Place<Spot[]>[] {
  const { u, into, middle, long } = beamOf(g, centre, gap);
  const pitch = (2 * MARK + 1) / Math.max(Math.abs(u[0]), Math.abs(u[1]));
  const reach = Math.min(300, (long - pitch * (count - 1)) / 2 - MARK - 4);
  if (long < 78 || reach < 0) return [];
  const step = Math.max(6.5, reach / 30);
  const off = touching(into, AGAINST);
  return [0, ...Array.from({ length: Math.floor(reach / step) }, (_, i) => [i + 1, -i - 1]).flat()].flatMap((k) =>
    [1, -1].map((side) => {
      const away: P2 = [into[0] * side, into[1] * side];
      const at = (i: number): P2 => add(add(middle, u, (k * step + (i - (count - 1) / 2) * pitch) * gap), away, off * gap);
      return { key: `row ${k} ${side}`, rank: Math.abs(k * step) * 0.0008 + (side === 1 ? 0 : 0.01), at: Array.from({ length: count }, (_, i) => ({ at: at(i), away })) };
    }),
  );
}

/** Where a mark can stand: against its thing, along it, then a step off. */
function besides(g: Geo, centre: P2, gap: number): Place<Spot>[] {
  const ring = (c: P2, r: number, angles: readonly number[], off = BESIDE): Place<Spot>[] =>
    [0, 1, 2].flatMap((row) =>
      angles.map((a, i) => {
        const dir: P2 = [Math.cos(a), Math.sin(a)];
        return { key: `${row} ${i}`, rank: row * 0.7 + i * 0.02, at: { at: add(c, dir, r + (touching(dir, off) + row * 26) * gap), away: dir } };
      }),
    );
  if (g.kind === "point") return ring(g.at, 4 * gap, DIAGONALS);
  if (g.kind === "circle") return ring(g.center, g.radius, DIAGONALS, g.radius > 2 * MARK * gap ? AGAINST : BESIDE);
  if (g.kind === "arc") {
    const from = angleAt(g.center, g.a);
    const by = sweep(from, angleAt(g.center, g.b));
    return ring(g.center, g.radius, [0.5, 0.35, 0.65, 0.2, 0.8].map((k) => from + by * k), g.radius > 2 * MARK * gap ? AGAINST : BESIDE);
  }
  if (g.kind === "path") {
    const run = g.runs[0] ?? [];
    return [0, 0.25, 0.5, 0.75].flatMap((k, i) => {
      const p = run[Math.floor(k * (run.length - 1))];
      return p === undefined ? [] : ring(p, 2 * gap, DIAGONALS).map((x) => ({ ...x, key: `${i} ${x.key}`, rank: x.rank + i * 0.05 }));
    });
  }
  const { u, into: n, middle: at, long } = beamOf(g, centre, gap);
  const reach = g.builtIn === true ? 10 : Math.floor(Math.max(0, long / 2 - 8) / 26);
  const steps = [0, ...Array.from({ length: Math.min(12, reach) }, (_, i) => [i + 1, -i - 1]).flat()];
  const spot = (x: number, y: number, rank: number): Place<Spot> => ({ key: `${x} ${y}`, rank, at: { at: add(add(at, u, x * gap), n, y * gap), away: [n[0] * Math.sign(y), n[1] * Math.sign(y)] } });
  const off = touching(n, AGAINST);
  const along = steps.flatMap((k, i) => [spot(k * 26, off, i * 0.02), spot(k * 26, -off, i * 0.02 + 0.01), spot(k * 26, off + 26, i * 0.02 + 1.4), spot(k * 26, -off - 26, i * 0.02 + 1.5)]);
  // Past its ends, in line with it. On it only where enough of it is left to take hold of.
  const past = Number.isFinite(long) ? [0, 1, 2].flatMap((k) => [1, -1].map((way) => ({ ...spot(way * (long / 2 + touching(u, BESIDE) + 4 + k * 26), 0, 0.3 + k * 0.1 + (way === 1 ? 0 : 0.01)), key: `end ${way * (k + 1)}` }))) : [];
  const astride = long < 200 ? [] : steps.slice(1).map((k, i) => spot(k * 26, 0, i * 0.02 + 0.6));
  return [...along, ...past, ...astride];
}

/** The open field: on its number where the arrows stay in sight, else close by. */
function beside(label: P2, lines: DimensionLines, half: P2, gap: number): Place<P2>[] {
  const steps = (k: 0 | 1): number[] => [0, half[k] / 2, half[k] * 0.75, ...[6, 18, 36, 60, 90].map((far) => half[k] + far * gap)].flatMap((s) => (s === 0 ? [0] : [-s, s]));
  return [
    { key: "on", rank: 0, at: label },
    ...[label, mid(lines.line[0]!, lines.line.at(-1)!)].flatMap((p, i) =>
      steps(0).flatMap((x, j) =>
        steps(1).map((y, k) => {
          const at: P2 = [p[0] + x, p[1] - y];
          return { key: `${i} ${j} ${k}`, rank: 0.1 + (dist(at, label) / gap) * 0.004, at };
        }),
      ),
    ),
  ];
}

export interface Arranged {
  /** Of each number, from the middle of what it measures. */
  readonly offsets: ReadonlyMap<string, P2>;
  readonly marks: readonly P2[];
  /** The middle of the open field; null with none open. */
  readonly field: P2 | null;
  /** The place each has, for the next frame of a drag to keep. */
  readonly kept: ReadonlyMap<string, string>;
}

/** The dimension that is being typed: `w` and `h` of its field (px), and where its own number would stand. */
export interface Typed {
  readonly d: Chip["d"] | (Omit<Chip["d"], "id"> & { id?: undefined });
  readonly offset: P2;
  readonly w: number;
  readonly h: number;
}

export function arrange(room: Room, { chips, marks, field, centre }: { chips: readonly Chip[]; marks: readonly Beside[]; field: Typed | null; centre: P2 }, held: ReadonlyMap<string, string> = new Map()): Arranged {
  const { all, gap } = room;
  const sheet = new Taken(room);
  const offs = new Map<string, P2>();
  const kept = new Map<string, string>();
  // What a person has placed stays there, and the rest goes round it.
  for (const c of chips) {
    if (c.put === undefined) continue;
    const lines = linesOf(c.d, all, c.put, gap, [c.w, CHIP_H]);
    offs.set(c.d.id, c.put);
    if (lines !== null) sheet.take(chipBox(lines.label, c.w, gap), lines);
  }
  const typed = field === null ? null : linesOf(field.d, all, field.offset, gap);
  if (typed !== null && field!.d.id === undefined) sheet.take(null, typed);
  // The shorter of two stands nearer to what is drawn, so that neither runs through the other's number.
  for (const c of chips.filter((x) => x.put === undefined).toSorted((a, b) => (measure(a.d, all) ?? 0) - (measure(b.d, all) ?? 0))) {
    const got = choose(
      offsets(c, all, centre, gap),
      (at) => {
        const lines = linesOf(c.d, all, at, gap, [c.w, CHIP_H]);
        return lines === null ? Infinity : sheet.hits(chipBox(lines.label, c.w, gap)) + sheet.lines(lines, c.d.of);
      },
      held.get(c.d.id),
    );
    if (got === null) continue;
    offs.set(c.d.id, got.at);
    kept.set(c.d.id, got.key);
    const lines = linesOf(c.d, all, got.at, gap, [c.w, CHIP_H])!;
    sheet.take(chipBox(lines.label, c.w, gap), lines);
  }
  let at: P2 | null = null;
  if (field !== null && typed !== null) {
    const half: P2 = [(field.w * gap) / 2, (field.h * gap) / 2];
    const label = typed.label;
    // Its own number is not shown while it is typed.
    const own = field.d.id === undefined ? -1 : sheet.boxes.findIndex((b) => b.at[0] === label[0] && b.at[1] === label[1]);
    if (own !== -1) sheet.boxes.splice(own, 1);
    const arrows = typed.arrows.map(({ at: tip, to }): Seg => ({ a: tip, b: add(tip, unit(sub(tip, to)), ARROW * gap) }));
    const got = choose(
      beside(label, typed, half, gap),
      (p) => {
        const box: Box = { at: p, half };
        const hidden = arrows.filter((s) => through(s, box)).length * HIT.line;
        // On its own line it hides what it stands on, and no more.
        const line = p === label ? polyline(typed.line).filter((s) => through(s, box)).length * HIT.line : 0;
        return sheet.hits(box) + hidden - line;
      },
      undefined,
    );
    at = got?.at ?? label;
    sheet.take({ at, half }, null);
  }
  const others = [...sheet.boxes];
  const stand = new Map<Beside, P2>();
  const cost = ({ at: p, away }: Spot, of: string): number => sheet.hits({ at: p, half: [MARK * gap, MARK * gap] }, of) + (sheet.crowds(p, away, of, others) ? HIT.near : 0);
  const put = (m: Beside, { at: p }: Spot, key: string): void => {
    stand.set(m, p);
    kept.set(`${m.id} ${m.of}`, key);
    sheet.take({ at: p, half: [(MARK + 0.5) * gap, (MARK + 0.5) * gap] }, null);
  };
  for (const of of new Set(marks.map((m) => m.of))) {
    const own = marks.filter((m) => m.of === of);
    const g = all.get(of)!;
    const { centre: from } = own[0]!;
    const total = (row: readonly Spot[]): number => row.reduce((sum, s) => Math.max(sum, cost(s, of)), 0);
    const row = g.kind === "line" ? choose(abreast(g, own.length, from, gap), total, held.get(`${own[0]!.id} ${of}`)) : null;
    if (row !== null && total(row.at) < 1) own.forEach((m, i) => put(m, row.at[i]!, row.key));
    else
      for (const m of own) {
        const got = choose(besides(g, from, gap), (s) => cost(s, of), held.get(`${m.id} ${of}`))!;
        put(m, got.at, got.key);
      }
  }
  const spots = marks.map((m) => stand.get(m)!);
  return { offsets: offs, marks: spots, field: at, kept };
}

/** All that the numbers and their lines reach, for the view to take in. */
export function reachOf(chips: readonly Chip[], { offsets: at }: Arranged, all: Geometry, gap: number): P2[] {
  return chips.flatMap((c) => {
    const lines = linesOf(c.d, all, at.get(c.d.id) ?? [0, 0], gap, [c.w, CHIP_H]);
    if (lines === null) return [];
    const { at: m, half } = chipBox(lines.label, c.w, gap);
    return [add(m, half), add(m, half, -1), ...lines.line, ...lines.witness.map(([, b]) => b)];
  });
}
