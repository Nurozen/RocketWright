/**
 * A part cut across, as a drawing: where a plane meets the triangles of the
 * worker's mesh, and the hatching of what is solid there. It says what a step
 * did to the part's cross-section, so the plane goes where it meets the most
 * of what the step made. Null when that is nowhere.
 */
import type { PartMeshFile } from "@rw/contracts";

type Body = { body: string; mesh: PartMeshFile };
type Point = readonly [number, number];

export interface SectionLine {
  a: Point;
  b: Point;
  /** On a face of the step's. */
  own: boolean;
}

export interface SectionPicture {
  axis: "X" | "Y" | "Z";
  /** Where the plane is along it (mm). */
  at: number;
  lines: readonly SectionLine[];
  hatch: readonly (readonly [Point, Point])[];
  box: { min: Point; max: Point };
}

const AXES = ["X", "Y", "Z"] as const;
/** What runs right and up in the drawing, seen from the positive end of the axis; along Y from the front. */
const ACROSS: Record<0 | 1 | 2, [number, number]> = { 0: [1, 2], 1: [0, 2], 2: [0, 1] };
/** Off a plane that corners lie in, where a triangle is met in a point or whole (mm). */
const ASIDE = 0.0137;
const HATCHES = 26;

interface Span {
  low: number;
  high: number;
}

export function sectionPicture(bodies: readonly Body[], isOwn: (body: string, face: number) => boolean): SectionPicture | null {
  const low = [Infinity, Infinity, Infinity];
  const high = [-Infinity, -Infinity, -Infinity];
  const own: Span[][] = [];
  for (const { body, mesh } of bodies)
    mesh.faces.forEach((f, index) => {
      const spans = [0, 1, 2].map(() => ({ low: Infinity, high: -Infinity }));
      for (let i = 3 * f.firstTriangle; i < 3 * (f.firstTriangle + f.triangleCount); i++)
        for (let k = 0; k < 3; k++) {
          const x = mesh.positions[3 * mesh.triangles[i]! + k]!;
          spans[k]!.low = Math.min(spans[k]!.low, x);
          spans[k]!.high = Math.max(spans[k]!.high, x);
        }
      for (let k = 0; k < 3; k++) {
        low[k] = Math.min(low[k]!, spans[k]!.low);
        high[k] = Math.max(high[k]!, spans[k]!.high);
      }
      if (isOwn(body, index)) own.push(spans);
    });
  if (own.length === 0) return null;
  const size = low.map((x, k) => high[k]! - x);
  const k = size.indexOf(Math.max(...size)) as 0 | 1 | 2;
  const along = own.map((s) => s[k]!).filter((s) => s.high - s.low > 4 * ASIDE);
  const middle = (low[k]! + high[k]!) / 2;
  const best = along
    .map((s) => (s.low + s.high) / 2)
    .map((x) => ({ x, met: along.filter((s) => s.low < x && x < s.high).length }))
    .sort((a, b) => b.met - a.met || Math.abs(a.x - middle) - Math.abs(b.x - middle))[0];
  if (best === undefined) return null;
  const lines = cutAt(bodies, k, best.x + ASIDE, isOwn);
  if (!lines.some((l) => l.own)) return null;
  const ends = lines.flatMap((l) => [l.a, l.b]);
  const box = { min: [Math.min(...ends.map((p) => p[0])), Math.min(...ends.map((p) => p[1]))] as const, max: [Math.max(...ends.map((p) => p[0])), Math.max(...ends.map((p) => p[1]))] as const };
  return { axis: AXES[k], at: best.x, lines, hatch: hatching(lines, Math.max(box.max[0] - box.min[0], box.max[1] - box.min[1]) / HATCHES), box };
}

function cutAt(bodies: readonly Body[], k: 0 | 1 | 2, at: number, isOwn: (body: string, face: number) => boolean): SectionLine[] {
  const [u, v] = ACROSS[k];
  const out: SectionLine[] = [];
  for (const { body, mesh } of bodies)
    mesh.faces.forEach((f, index) => {
      const mine = isOwn(body, index);
      for (let t = f.firstTriangle; t < f.firstTriangle + f.triangleCount; t++) {
        const met: Point[] = [];
        for (let e = 0; e < 3; e++) {
          const p = 3 * mesh.triangles[3 * t + e]!;
          const q = 3 * mesh.triangles[3 * t + ((e + 1) % 3)]!;
          const [a, b] = [mesh.positions[p + k]! - at, mesh.positions[q + k]! - at];
          if (a < 0 === b < 0) continue;
          const s = a / (a - b);
          const mix = (i: number): number => mesh.positions[p + i]! + s * (mesh.positions[q + i]! - mesh.positions[p + i]!);
          met.push([mix(u), mix(v)]);
        }
        if (met.length === 2) out.push({ a: met[0]!, b: met[1]!, own: mine });
      }
    });
  return out;
}

/** Slanted lines `gap` apart over what is inside: a line goes in and out of the solid each time it meets its outline. */
function hatching(lines: readonly SectionLine[], gap: number): [Point, Point][] {
  if (!(gap > 0)) return [];
  const along = (p: Point): number => (p[0] + p[1]) * Math.SQRT1_2;
  const over = (p: Point): number => (p[1] - p[0]) * Math.SQRT1_2;
  const at = (s: number, h: number): Point => [(s - h) * Math.SQRT1_2, (s + h) * Math.SQRT1_2];
  const all = lines.map((l) => ({ s: [along(l.a), along(l.b)] as const, h: [over(l.a), over(l.b)] as const }));
  const out: [Point, Point][] = [];
  const last = Math.max(...all.flatMap((l) => l.h));
  for (let h = Math.min(...all.flatMap((l) => l.h)) + gap / 2; h < last; h += gap) {
    const met = all.flatMap(({ s, h: [a, b] }) => (a < h === b < h ? [] : [s[0] + ((h - a) / (b - a)) * (s[1] - s[0])])).sort((a, b) => a - b);
    for (let i = 0; i + 1 < met.length; i += 2) out.push([at(met[i]!, h), at(met[i + 1]!, h)]);
  }
  return out;
}
