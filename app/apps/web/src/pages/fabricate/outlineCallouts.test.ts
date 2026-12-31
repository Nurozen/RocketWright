/**
 * The outline sheet's callouts (`sheetCallouts`): at any part proportion and
 * zoom, no centre line, dimension line, extension line or tick crosses a
 * label, every label has a knockout under it, and centre lines end short of
 * the dimension lines. Also the 3D preview's label placement
 * (`overlayPlace.ts`): beside a line on the side away from the part.
 */
import { describe, expect, it } from "vitest";
import { CALLOUT, calloutMargins, sheetCallouts, sheetView, type Circle } from "./OutlinePreview.tsx";
import { boxesOverlap, keptIn, labelBesideLine, labelOnLeader, labelSize } from "./overlayPlace.ts";

type Seg = { x1: number; y1: number; x2: number; y2: number };
type Rect = { x: number; y: number; w: number; h: number };

/** Whether segment `s` meets rectangle `r` (Liang-Barsky clip). */
function segHitsRect(s: Seg, r: Rect): boolean {
  const dx = s.x2 - s.x1;
  const dy = s.y2 - s.y1;
  let t0 = 0;
  let t1 = 1;
  const clip = (p: number, q: number): boolean => {
    if (Math.abs(p) < 1e-12) return q >= 0;
    const t = q / p;
    if (p < 0) {
      if (t > t1) return false;
      if (t > t0) t0 = t;
    } else {
      if (t < t0) return false;
      if (t < t1) t1 = t;
    }
    return true;
  };
  return clip(-dx, s.x1 - r.x) && clip(dx, r.x + r.w - s.x1) && clip(-dy, s.y1 - r.y) && clip(dy, r.y + r.h - s.y1) && t0 <= t1;
}

/** A part's drawing: its box (mm) and its circles (outer first), as the preview reads them. */
interface Case {
  name: string;
  box: Rect;
  outer: Circle | null;
  size: [string, string];
}

const ring = (d: number): Case => ({ name: `ring ${d} mm`, box: { x: 0, y: 0, w: d, h: d }, outer: { cx: d / 2, cy: d / 2, r: d / 2 }, size: [`${d} mm`, `${d} mm`] });
const CASES: Case[] = [
  ring(94),
  ring(18),
  ring(400),
  { name: "wide fin", box: { x: 0, y: 0, w: 220, h: 40 }, outer: null, size: ["220 mm", "40 mm"] },
  { name: "tall strip", box: { x: 0, y: 0, w: 8, h: 300 }, outer: null, size: ["8 mm", "300 mm"] },
  { name: "tiny disc", box: { x: 0, y: 0, w: 3, h: 3 }, outer: { cx: 1.5, cy: 1.5, r: 1.5 }, size: ["3 mm", "3 mm"] },
  { name: "long label on a narrow part", box: { x: -4, y: 2, w: 6.25, h: 122.125 }, outer: null, size: ["6.25 mm", "122.125 mm"] },
];
const STAGES = [
  { w: 820, h: 480 },
  { w: 1400, h: 900 },
  { w: 420, h: 300 },
];

describe("outline callouts", () => {
  for (const c of CASES) {
    for (const stage of STAGES) {
      it(`keep every line off every label: ${c.name} on a ${stage.w} x ${stage.h} sheet`, () => {
        const { scale } = sheetView(c.box, stage, { w: 200, h: 80 }, calloutMargins(c.size[1]));
        const out = sheetCallouts(c.box, scale, [c.outer], c.size);
        expect(out.labels.map((l) => l.text)).toEqual(c.size);
        const lines = [...out.dims, ...out.centres];
        for (const l of out.labels) {
          // The knockout holds the label.
          expect(l.x).toBeGreaterThan(l.box.x);
          expect(l.x).toBeLessThan(l.box.x + l.box.w);
          expect(l.box.h * scale).toBeCloseTo(CALLOUT.labelH, 6);
          for (const s of lines) expect(segHitsRect(s, l.box), `${l.axis} label vs ${JSON.stringify(s)}`).toBe(false);
        }
        // The two labels stay apart.
        const [x, y] = out.labels;
        expect(boxesOverlap({ x: x!.x, y: x!.y }, x!.box, { x: y!.x, y: y!.y }, y!.box)).toBe(false);
      });
    }
  }

  it("ends the centre lines short of the dimension lines, past the circle's edge", () => {
    const c = ring(94);
    const scale = 4;
    const out = sheetCallouts(c.box, scale, [c.outer], c.size);
    const yb = c.box.y + c.box.h + CALLOUT.gap / scale;
    const xr = c.box.x + c.box.w + CALLOUT.gap / scale;
    const [h, v] = out.centres;
    expect(h!.x2).toBeLessThanOrEqual(xr - CALLOUT.centreClear / scale + 1e-9);
    expect(v!.y2).toBeLessThanOrEqual(yb - CALLOUT.centreClear / scale + 1e-9);
    // Still past the circle: a centre line reads as one.
    expect(h!.x2).toBeGreaterThan(c.outer!.cx + c.outer!.r);
    expect(v!.y2).toBeGreaterThan(c.outer!.cy + c.outer!.r);
    expect(h!.x1).toBeLessThan(c.outer!.cx - c.outer!.r);
  });

  it("draws centre lines alone, unclamped, without dimensions", () => {
    const c = ring(94);
    const out = sheetCallouts(c.box, 4, [c.outer, null], null);
    expect(out.dims).toEqual([]);
    expect(out.labels).toEqual([]);
    expect(out.centres).toHaveLength(2);
  });

  it("leaves room under and beside the drawing for the labels", () => {
    const m = calloutMargins("122.125 mm");
    expect(m.bottom).toBeGreaterThanOrEqual(CALLOUT.gap + CALLOUT.labelGap + CALLOUT.labelH);
    expect(m.right).toBeGreaterThan(CALLOUT.gap + CALLOUT.labelGap + 70);
  });
});

describe("3D preview labels", () => {
  const away = { x: 400, y: 200 };

  it("put a dimension label beside its line, on the far side from the part, clear of the line", () => {
    for (const [a, b] of [
      [{ x: 200, y: 400 }, { x: 420, y: 460 }],
      [{ x: 600, y: 300 }, { x: 700, y: 120 }],
      [{ x: 150, y: 120 }, { x: 150, y: 380 }],
    ] as const) {
      const size = labelSize("X 224.935 mm");
      const at = labelBesideLine(a, b, away, size, 6);
      const mid = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
      // Farther from the part than the line is.
      expect(Math.hypot(at.x - away.x, at.y - away.y)).toBeGreaterThan(Math.hypot(mid.x - away.x, mid.y - away.y));
      // The line does not run through the label.
      expect(segHitsRect({ x1: a.x, y1: a.y, x2: b.x, y2: b.y }, { x: at.x - size.w / 2, y: at.y - size.h / 2, w: size.w, h: size.h })).toBe(false);
    }
  });

  it("holds the origin label off the part on a leader pointing away from it", () => {
    const p = { x: 300, y: 150 };
    const size = labelSize("Origin");
    const { label, end } = labelOnLeader(p, away, size, 26);
    expect(Math.hypot(end.x - p.x, end.y - p.y)).toBeCloseTo(26, 6);
    expect(Math.hypot(label.x - away.x, label.y - away.y)).toBeGreaterThan(Math.hypot(p.x - away.x, p.y - away.y) + 26);
    // The label does not cover the point it names.
    expect(boxesOverlap(label, size, p, { w: 2, h: 2 })).toBe(false);
    // A point on the part's centre still gets a leader.
    expect(labelOnLeader(away, away, size, 26).end).not.toEqual(away);
  });
});

describe("a label near the edge", () => {
  it("is moved in as little as shows all of it", () => {
    const stage = { w: 800, h: 600 };
    const size = { w: 80, h: 22 };
    expect(keptIn({ x: 400, y: 300 }, size, stage)).toEqual({ x: 400, y: 300 });
    expect(keptIn({ x: 10, y: 300 }, size, stage)).toEqual({ x: 46, y: 300 });
    expect(keptIn({ x: 795, y: 599 }, size, stage)).toEqual({ x: 754, y: 583 });
  });
});
