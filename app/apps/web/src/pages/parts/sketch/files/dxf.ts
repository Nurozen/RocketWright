/**
 * Reads the curves of a DXF drawing: lines, circles, arcs, ellipses, polylines
 * with their bulges, splines, and what is placed as a block. The file is pairs
 * of lines, a group code and a value, as Autodesk's published DXF reference
 * gives them. Flat: a third coordinate is not looked at.
 */
import { dist, firstOver, splinePoint } from "../geom.ts";
import type { P2 } from "../model.ts";
import { after, on, Pen, STAY, type Affine, type FileDrawing } from "./curves.ts";

type Pair = readonly [code: number, value: string];
interface Thing {
  type: string;
  pairs: readonly Pair[];
}

/** $INSUNITS, in mm. */
const UNITS: Readonly<Record<string, number>> = { 1: 25.4, 2: 304.8, 4: 1, 5: 10, 6: 1000, 8: 25.4e-6, 9: 0.0254, 10: 914.4, 13: 0.001, 14: 100 };
/** What a person calls what is left out. */
const CALLED: Readonly<Record<string, string>> = { TEXT: "text", MTEXT: "text", ATTRIB: "text", ATTDEF: "text", DIMENSION: "dimension", HATCH: "hatch", LEADER: "leader", MULTILEADER: "leader", IMAGE: "picture", "3DFACE": "3D face", "3DSOLID": "3D solid", REGION: "region", SOLID: "filled shape", VIEWPORT: "", POINT: "point", BODY: "3D solid", MESH: "3D mesh", XLINE: "endless line", RAY: "endless line", TOLERANCE: "tolerance frame" };
/** Blocks in blocks go no deeper. */
const DEEP = 12;

/** `taken`: what a length of 1 in it is to be taken for, mm, in place of what it says. */
export function readDxf(text: string, taken?: number): FileDrawing {
  if (text.startsWith("AutoCAD Binary DXF")) throw new Error("This is a binary DXF. Save it as an ASCII DXF, and bring that in.");
  // Some programs leave blank lines at the end, and some put a control character there.
  let ends = text.length;
  while (ends > 0 && (text[ends - 1]!.trim() === "" || text[ends - 1] === "\x1a")) ends--;
  const lines = text.slice(0, ends).split(/\r\n|\r|\n/);
  const pairs: Pair[] = [];
  for (let i = 0; i + 1 < lines.length; i += 2) {
    const code = Number(lines[i]);
    if (lines[i]!.trim() === "" || !Number.isInteger(code)) throw new Error(i < 4 ? "This is not a DXF drawing." : `The DXF drawing is damaged at line ${i + 1}.`);
    const value = lines[i + 1]!.trim();
    if (code === 0 && value === "EOF") break;
    pairs.push([code, value]);
  }
  const sections = new Map<string, Pair[]>();
  let now: Pair[] | null = null;
  pairs.forEach((p, i) => {
    if (p[0] === 0 && p[1] === "SECTION") sections.set(pairs[i + 1]?.[1] ?? "", (now = []));
    else if (p[0] === 0 && p[1] === "ENDSEC") now = null;
    else now?.push(p);
  });
  const drawn = sections.get("ENTITIES");
  if (drawn === undefined) throw new Error("This DXF drawing has no curves in it.");
  const header = sections.get("HEADER") ?? [];
  const at = header.findIndex(([c, v]) => c === 9 && v === "$INSUNITS");
  const unit = at === -1 ? null : (UNITS[header[at + 1]?.[1] ?? ""] ?? null);

  const blocks = new Map<string, { base: P2; things: Thing[] }>();
  let block: { base: P2; things: Thing[] } | null = null;
  for (const t of things(sections.get("BLOCKS") ?? [])) {
    if (t.type === "BLOCK") blocks.set(word(t, 2), (block = { base: place(t, 10), things: [] }));
    else if (t.type === "ENDBLK") block = null;
    else block?.things.push(t);
  }
  const pen = new Pen(taken ?? unit ?? 1);
  draw(pen, things(drawn), STAY, blocks, 0);
  pen.look(true);
  return { curves: pen.curves, unit, off: pen.off, left: pen.left() };
}

function things(pairs: readonly Pair[]): Thing[] {
  const out: { type: string; pairs: Pair[] }[] = [];
  for (const p of pairs) {
    if (p[0] === 0) out.push({ type: p[1], pairs: [] });
    else out.at(-1)?.pairs.push(p);
  }
  return out;
}
const word = (t: Thing, code: number): string => t.pairs.find(([c]) => c === code)?.[1] ?? "";
const num = (t: Thing, code: number, or = 0): number => {
  const v = Number(t.pairs.find(([c]) => c === code)?.[1]);
  return Number.isFinite(v) && t.pairs.some(([c]) => c === code) ? v : or;
};
const all = (t: Thing, code: number): number[] => t.pairs.flatMap(([c, v]) => (c === code ? [Number(v)] : []));
/** A place: its y has a code ten higher than its x. */
const place = (t: Thing, code: number): P2 => [num(t, code), num(t, code + 10)];
const places = (t: Thing, code: number): P2[] => {
  const [x, y] = [all(t, code), all(t, code + 10)];
  return x.map((v, i) => [v, y[i] ?? 0]);
};
const rad = (deg: number): number => (deg * Math.PI) / 180;

function draw(pen: Pen, list: readonly Thing[], by: Affine, blocks: ReadonlyMap<string, { base: P2; things: Thing[] }>, deep: number): void {
  for (let i = 0; i < list.length; i++) {
    const t = list[i]!;
    pen.look();
    pen.weigh(t.pairs.length);
    // On a sheet of the layout, not in the drawing.
    if (num(t, 67) === 1) continue;
    // Its places are in axes of its own, by the way it is seen from. These two have the drawing's.
    if (t.type !== "LINE" && t.type !== "SPLINE" && Math.hypot(num(t, 210), num(t, 220)) > 1e-6) {
      pen.leave("tilted curve");
      continue;
    }
    // Looked at from behind, x goes the other way.
    const m = num(t, 230, 1) < 0 && t.type !== "LINE" && t.type !== "ELLIPSE" && t.type !== "SPLINE" ? after(by, [-1, 0, 0, 1, 0, 0]) : by;
    const circle = (r: number, from?: number, to?: number): void => pen.round(m, place(t, 10), [r, 0], [0, r], from, to);
    const sweep = (a: number, b: number): number => {
      const d = (b - a) % (2 * Math.PI);
      return d <= 1e-9 ? d + 2 * Math.PI : d;
    };
    switch (t.type) {
      case "LINE":
        pen.line(on(m, place(t, 10)), on(m, place(t, 11)));
        break;
      case "CIRCLE":
        circle(num(t, 40));
        break;
      case "ARC":
        circle(num(t, 40), rad(num(t, 50)), sweep(rad(num(t, 50)), rad(num(t, 51))));
        break;
      case "ELLIPSE": {
        const [u, k] = [place(t, 11), num(t, 40, 1) * (num(t, 230, 1) < 0 ? -1 : 1)];
        const [from, to] = [num(t, 41), num(t, 42, 2 * Math.PI)];
        pen.round(m, place(t, 10), u, [-u[1] * k, u[0] * k], from, sweep(from, to));
        break;
      }
      case "LWPOLYLINE": {
        // A bulge comes after the corner it leaves from.
        const corners: { at: P2; bulge: number }[] = [];
        for (const [c, v] of t.pairs) {
          if (c === 10) corners.push({ at: [Number(v), 0], bulge: 0 });
          const last = corners.at(-1);
          if (last === undefined) continue;
          if (c === 20) last.at = [last.at[0], Number(v)];
          if (c === 42) last.bulge = Number(v);
        }
        polyline(pen, m, corners, (num(t, 70) & 1) === 1);
        break;
      }
      case "POLYLINE": {
        const corners: { at: P2; bulge: number }[] = [];
        while (list[i + 1]?.type === "VERTEX") {
          const v = list[++i]!;
          pen.weigh(v.pairs.length + 1);
          // Control points of a fitted curve are not on it.
          if ((num(v, 70) & 16) === 0) corners.push({ at: place(v, 10), bulge: num(v, 42) });
        }
        if ((num(t, 70) & (16 | 64)) !== 0) pen.leave("3D mesh");
        else polyline(pen, m, corners, (num(t, 70) & 1) === 1);
        break;
      }
      case "SPLINE":
        spline(pen, m, t);
        break;
      case "INSERT": {
        const b = blocks.get(word(t, 2));
        if (b === undefined || deep >= DEEP) {
          pen.leave("block");
          break;
        }
        const [x, y] = place(t, 10);
        const [sx, sy, a] = [num(t, 41, 1), num(t, 42, 1), rad(num(t, 50))];
        const [cols, rows] = [Math.max(1, num(t, 70, 1)), Math.max(1, num(t, 71, 1))];
        for (let r = 0; r < rows; r++)
          for (let c = 0; c < cols; c++) {
            pen.look();
            const turn: Affine = [Math.cos(a), Math.sin(a), -Math.sin(a), Math.cos(a), x, y];
            const step: Affine = [sx, 0, 0, sy, c * num(t, 44), r * num(t, 45)];
            draw(pen, b.things, after(m, after(turn, after(step, [1, 0, 0, 1, -b.base[0], -b.base[1]]))), blocks, deep + 1);
          }
        break;
      }
      case "SEQEND":
      case "VIEWPORT":
        break;
      default:
        pen.leave(CALLED[t.type] ?? t.type.toLowerCase());
    }
  }
}

function polyline(pen: Pen, m: Affine, corners: readonly { at: P2; bulge: number }[], closed: boolean): void {
  const n = corners.length;
  for (let i = 0; i < (closed && n > 1 ? n : n - 1); i++) {
    const [{ at: a, bulge }, { at: b }] = [corners[i]!, corners[(i + 1) % n]!];
    if (Math.abs(bulge) < 1e-9) {
      pen.line(on(m, a), on(m, b));
      continue;
    }
    // The bulge is the tangent of a quarter of the angle the arc goes through, more than 0 to the left.
    const chord: P2 = [b[0] - a[0], b[1] - a[1]];
    const k = (1 - bulge * bulge) / (4 * bulge);
    const c: P2 = [(a[0] + b[0]) / 2 - k * chord[1], (a[1] + b[1]) / 2 + k * chord[0]];
    const r = Math.hypot(a[0] - c[0], a[1] - c[1]);
    pen.round(m, c, [r, 0], [0, r], Math.atan2(a[1] - c[1], a[0] - c[0]), 4 * Math.atan(bulge));
  }
}

function spline(pen: Pen, m: Affine, t: Thing): void {
  const [degree, knots, weights, points] = [num(t, 71, 3), all(t, 40), all(t, 41), places(t, 10).map((p) => on(m, p))];
  if (points.length <= degree || knots.length !== points.length + degree + 1 || knots.some((k, i) => i > 0 && !(knots[i - 1]! <= k))) {
    const fit = places(t, 11).map((p) => on(m, p)).filter((p, i, all) => i === 0 || dist(p, all[i - 1]!) > 0);
    if (fit.length < 2) return pen.leave("damaged spline");
    return fit.length === 2 ? pen.line(fit[0]!, fit[1]!) : pen.spline(fit);
  }
  if (degree === 1) return pen.run(points);
  const w = weights.length === points.length ? weights : undefined;
  // Stretches between knots; one that is there `degree` times is a corner.
  const stops = [...new Set(knots.slice(degree, points.length + 1))];
  let run: ((u: number) => P2)[] = [];
  stops.slice(1).forEach((to, i) => {
    const from = stops[i]!;
    // The stretch is the one from `from` on, also at its far end.
    const above = firstOver(knots, from);
    if (i > 0 && above - degree >= 0 && knots[above - degree] === from) {
      pen.smooth(run);
      run = [];
    }
    run.push((u) => splinePoint(degree, knots, points, w, from + (to - from) * u, above - 1));
  });
  pen.smooth(run);
}
