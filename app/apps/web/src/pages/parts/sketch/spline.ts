/**
 * The smooth curve through points, as the CAD worker draws it: cubic, its bend
 * going on through every point, each stretch as long in the parameter as the
 * straight line between its ends, and straight at an open end. A spline is seen
 * while it is drawn, and a curve of a file is judged against it, before the
 * worker has said anything.
 */
import type { P2 } from "./model.ts";

/** One stretch, by its Bézier points. */
export type Cubic = readonly [P2, P2, P2, P2];

const lerp = (a: P2, b: P2, t: number): P2 => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
export function cubicAt([a, b, c, d]: Cubic, t: number): P2 {
  const [p, q, r] = [lerp(a, b, t), lerp(b, c, t), lerp(c, d, t)];
  return lerp(lerp(p, q, t), lerp(q, r, t), t);
}

/** Solves a band of three, `low` x[i-1] + `mid` x[i] + `high` x[i+1] = `to`. */
function band(low: readonly number[], mid: readonly number[], high: readonly number[], to: readonly number[]): number[] {
  const n = mid.length;
  const [c, d]: [number[], number[]] = [[], []];
  for (let i = 0; i < n; i++) {
    const m = mid[i]! - (i === 0 ? 0 : low[i]! * c[i - 1]!);
    c.push(high[i]! / m);
    d.push((to[i]! - (i === 0 ? 0 : low[i]! * d[i - 1]!)) / m);
  }
  for (let i = n - 2; i >= 0; i--) d[i] = d[i]! - c[i]! * d[i + 1]!;
  return d;
}

/** The slopes at the points, for one coordinate. */
function slopes(v: readonly number[], h: readonly number[], closed: boolean): number[] {
  const n = v.length;
  const rise = (i: number): number => (v[(i + 1) % n]! - v[i]!) / h[i]!;
  if (!closed) {
    const row = (i: number): [number, number, number, number] => (i === 0 ? [0, 2, 1, 3 * rise(0)] : i === n - 1 ? [1, 2, 0, 3 * rise(n - 2)] : [h[i]!, 2 * (h[i - 1]! + h[i]!), h[i - 1]!, 3 * (h[i]! * rise(i - 1) + h[i - 1]! * rise(i))]);
    const rows = v.map((_, i) => row(i));
    return band(rows.map((r) => r[0]), rows.map((r) => r[1]), rows.map((r) => r[2]), rows.map((r) => r[3]));
  }
  // Round and round: the band with its two corners, which one more solution takes out.
  const before = (i: number): number => (i + n - 1) % n;
  const low = v.map((_, i) => h[i]!);
  const high = v.map((_, i) => h[before(i)]!);
  const mid = v.map((_, i) => 2 * (h[before(i)]! + h[i]!));
  const to = v.map((_, i) => 3 * (h[i]! * rise(before(i)) + h[before(i)]! * rise(i)));
  const g = -mid[0]!;
  const bent = mid.map((m, i) => (i === 0 ? m - g : i === n - 1 ? m - (low[0]! * high[n - 1]!) / g : m));
  const x = band(low, bent, high, to);
  const z = band(low, bent, high, v.map((_, i) => (i === 0 ? g : i === n - 1 ? high[n - 1]! : 0)));
  const k = (x[0]! + (low[0]! * x[n - 1]!) / g) / (1 + z[0]! + (low[0]! * z[n - 1]!) / g);
  return x.map((a, i) => a - k * z[i]!);
}

/** Through the points in turn, and back to the first when it is closed. */
export function splineThrough(points: readonly P2[], closed = false): Cubic[] {
  const n = points.length;
  if (n < 2) return [];
  const round = closed && n > 2;
  const h = points.map((p, i) => Math.max(1e-9, Math.hypot(points[(i + 1) % n]![0] - p[0], points[(i + 1) % n]![1] - p[1])));
  const [x, y] = [slopes(points.map((p) => p[0]), h, round), slopes(points.map((p) => p[1]), h, round)];
  return Array.from({ length: round ? n : n - 1 }, (_, i): Cubic => {
    const j = (i + 1) % n;
    const [a, b, k] = [points[i]!, points[j]!, h[i]! / 3];
    return [a, [a[0] + k * x[i]!, a[1] + k * y[i]!], [b[0] - k * x[j]!, b[1] - k * y[j]!], b];
  });
}

/** For drawing it. */
export const splineRun = (points: readonly P2[], closed = false): P2[] => {
  const all = splineThrough(points, closed);
  return all.flatMap((c, i) => Array.from({ length: i === all.length - 1 ? 17 : 16 }, (_, k) => cubicAt(c, k / 16)));
};
