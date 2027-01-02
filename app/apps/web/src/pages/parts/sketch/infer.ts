/**
 * What a place that is about to be clicked is taken to mean: on a point, in the
 * middle of a line, on a curve; level, upright, along or square to another
 * line, or touching a round one. What is found is shown before the click and
 * written as constraints after it.
 */
import { add, circleThrough, cross, dist, dot, footOn, hits, len, meet, mid, nearestOn, sub, unit, type Geo, type Geometry } from "./geom.ts";
import { BUILT_IN, type P2 } from "./model.ts";

/** The end lies on something: `of` is a point (coincident), a line's middle (midpoint) or a curve (coincident). */
export interface OnThing {
  type: "coincident" | "midpoint";
  of: string;
}
/** The line runs a way; `of` is what it is parallel, square or tangent to. */
export interface Way {
  type: "horizontal" | "vertical" | "parallel" | "perpendicular" | "tangent";
  of?: string;
}
export interface Snap {
  at: P2;
  on: OnThing | null;
  way: Way | null;
}

export const plain = (at: P2): Snap => ({ at, on: null, way: null });

/** Off by more than this it is not meant (radians). */
const TILT = (5 * Math.PI) / 180;

export interface Reach {
  all: Geometry;
  /** How near is near (mm). */
  reach: number;
  /** What is not to be snapped to: what is being drawn itself. */
  skip?: ReadonlySet<string>;
}

/** Where the pointer is on something. */
export function placeAt(p: P2, { all, reach, skip }: Reach): Snap {
  const near = hits(all, p, reach).filter((g) => skip?.has(g.id) !== true);
  const point = near.find((g) => g.kind === "point");
  if (point?.kind === "point") return { at: point.at, on: { type: "coincident", of: point.id }, way: null };
  for (const g of near) if (g.kind === "line" && g.builtIn !== true && dist(p, mid(g.a, g.b)) <= reach * 1.4) return { at: mid(g.a, g.b), on: { type: "midpoint", of: g.id }, way: null };
  const curve = near.find((g) => g.kind !== "point" && !(g.kind === "path" && g.whole === true));
  return curve === undefined ? plain(p) : { at: nearestOn(curve, p), on: { type: "coincident", of: curve.id }, way: null };
}

const line = (g: Geo): g is Geo & { kind: "line" } => g.kind === "line";
const round = (g: Geo): g is Geo & ({ kind: "circle" } | { kind: "arc" }) => g.kind === "circle" || g.kind === "arc";

/** The other end of a line from `from`. `started` is what the first end lies on, for a line that leaves a round one. */
export function lineEnd(p: P2, from: P2, started: readonly string[], r: Reach): Snap {
  const { all, reach, skip } = r;
  const place = placeAt(p, r);
  const own = started.flatMap((id) => all.get(id) ?? []);
  // Touching what it comes to.
  for (const g of hits(all, p, reach).filter(round)) {
    if (skip?.has(g.id) === true || started.includes(g.id)) continue;
    const t = tangentPoints(from, g.center, g.radius).toSorted((a, b) => dist(a, p) - dist(b, p))[0];
    if (t !== undefined && dist(t, p) <= reach * 1.4 && dist(nearestOn(g, t), t) < reach / 10) return { at: t, on: { type: "coincident", of: g.id }, way: { type: "tangent", of: g.id } };
  }
  if (place.on !== null && (place.on.type === "midpoint" || all.get(place.on.of)?.kind === "point")) return place;
  const size = dist(p, from);
  if (size < reach) return place;
  const near = [...all.values()].filter(line).filter((g) => skip?.has(g.id) !== true && g.builtIn !== true && (own.includes(g) || dist(from, nearestOn(g, from)) < reach || dist(p, nearestOn(g, p)) < reach * 12));
  const ways: { way: Way; dir: P2; rank: number }[] = [
    { way: { type: "horizontal" }, dir: [1, 0], rank: 0 },
    { way: { type: "vertical" }, dir: [0, 1], rank: 0 },
    ...own.filter(round).map((g) => ({ way: { type: "tangent", of: g.id } as const, dir: unit([-(from[1] - g.center[1]), from[0] - g.center[0]]), rank: 1 })),
    ...near.flatMap((g) => {
      const u = unit(sub(g.b, g.a));
      // Level and upright lines have those words for it.
      if (Math.abs(u[0]) < 1e-9 || Math.abs(u[1]) < 1e-9) return [];
      return [
        { way: { type: "perpendicular", of: g.id } as const, dir: [-u[1], u[0]] as P2, rank: 2 },
        { way: { type: "parallel", of: g.id } as const, dir: u, rank: 3 },
      ];
    }),
  ];
  const d = sub(p, from);
  const best = ways
    .map((w) => ({ ...w, off: Math.abs(cross(w.dir, d)) }))
    .filter((w) => w.off <= reach && w.off / size <= Math.sin(TILT))
    .toSorted((a, b) => a.rank - b.rank || a.off - b.off)[0];
  if (best === undefined) return place;
  const along = add(from, best.dir, dot(d, best.dir));
  // Both on a line and level: where the two meet.
  const on = place.on === null ? undefined : all.get(place.on.of);
  if (on?.kind === "line") {
    const at = meet(from, add(from, best.dir), on.a, on.b);
    if (at !== null && dist(at, p) <= reach * 2) return { at, on: place.on, way: best.way };
    return Math.abs(cross(best.dir, unit(sub(on.b, on.a)))) < 1e-6 ? { at: along, on: null, way: best.way } : place;
  }
  return place.on === null ? { at: along, on: null, way: best.way } : place;
}

/** Where the lines from a point touch a circle. */
function tangentPoints(p: P2, c: P2, r: number): P2[] {
  const d = dist(p, c);
  if (d <= r * (1 + 1e-9)) return [];
  const u = unit(sub(p, c));
  const [along, off] = [(r * r) / d, (r * Math.sqrt(d * d - r * r)) / d];
  return [1, -1].map((s) => add(add(c, u, along), [-u[1], u[0]], s * off));
}

/** The rim of a circle about `center`: through a point, or touching a line or a round one. */
export function rimAt(p: P2, center: P2, r: Reach): Snap {
  const place = placeAt(p, r);
  if (place.on !== null && place.on.type === "coincident" && r.all.get(place.on.of)?.kind === "point") return place;
  const radius = dist(p, center);
  for (const g of r.all.values()) {
    if (r.skip?.has(g.id) === true || (g.kind !== "line" && !round(g))) continue;
    const touch = g.kind === "line" ? footOn(center, g.a, g.b) : add(g.center, unit(sub(center, g.center)), g.radius);
    const near = dist(nearestOn(g, touch), touch) < 1e-6 && dist(touch, center) > r.reach;
    // Only where the pointer is by it: a circle near a line is not always meant to touch it.
    if (near && Math.abs(dist(touch, center) - radius) <= r.reach && dist(p, nearestOn(g, p)) <= r.reach * 3) return { at: add(center, unit(sub(p, center)), dist(touch, center)), on: null, way: { type: "tangent", of: g.id } };
  }
  return plain(p);
}

/** The third place of an arc from `start` to `end`: going on from a line without a corner. */
export function bowAt(p: P2, start: P2, end: P2, started: readonly string[], ended: readonly string[], r: Reach): Snap {
  const { all, reach } = r;
  for (const [from, to, ids] of [
    [start, end, started],
    [end, start, ended],
  ] as const) {
    const near = new Set([...ids, ...hits(all, from, reach / 4).map((g) => g.id)]);
    for (const id of near) {
      const g = all.get(id);
      if (g?.kind !== "line" || BUILT_IN.has(id)) continue;
      const n = unit([-(g.b[1] - g.a[1]), g.b[0] - g.a[0]]);
      const chord = sub(to, from);
      const k = dot(chord, n);
      if (Math.abs(k) < 1e-9) continue;
      const center = add(from, n, dot(chord, chord) / (2 * k));
      const radius = dist(center, from);
      if (Math.abs(dist(p, center) - radius) <= reach) return { at: add(center, unit(sub(p, center)), radius), on: null, way: { type: "tangent", of: id } };
    }
  }
  return plain(p);
}

/** The arc through three places, counter-clockwise from the first it names. */
export function arcBy(start: P2, end: P2, through: P2): { center: P2; radius: number; flipped: boolean } | null {
  const c = circleThrough(start, end, through);
  return c === null || len(sub(start, end)) < 1e-9 ? null : { ...c, flipped: cross(sub(through, start), sub(end, start)) < 0 };
}
