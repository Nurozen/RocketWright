/** Camera auto-fit placement (fit.ts): largest clear scale and alignment. */
import { describe, expect, it } from "vitest";
import { alignOffset, fitPlacement, focusPlacement, footprintClear, unionRect, type FitRect } from "./fit.ts";

// A diagonal "rocket" footprint from (0, 0) to (100, 100), slices of 10 px.
const diag: FitRect[] = Array.from({ length: 10 }, (_, i) => ({ x: i * 10, y: i * 10, w: 12, h: 12 }));

describe("fit placement", () => {
  it("uses the full rect when nothing is in the way", () => {
    const p = fitPlacement(diag, { x: 0, y: 0, w: 220, h: 330 }, [], 0);
    expect(p.clear).toBe(true);
    expect(p.scale).toBeCloseTo(220 / 102, 9);
    expect(p.ax).toBe(0.5);
  });

  it("keeps clear of an inspector at the top right and lets the aft end pass under it", () => {
    const rect = { x: 0, y: 0, w: 400, h: 400 };
    const inspector = { x: 300, y: 0, w: 100, h: 200 };
    const p = fitPlacement(diag, rect, [inspector], 4);
    expect(p.clear).toBe(true);
    // The diagonal misses the inspector corner even at full size: the slices cross x = 300 below y = 200.
    expect(p.scale).toBeGreaterThan(3);
    const b = unionRect(diag)!;
    const s = p.scale;
    const scaled = diag.map((r) => ({ x: (r.x - b.x) * s, y: (r.y - b.y) * s, w: r.w * s, h: r.h * s }));
    const [tx, ty] = alignOffset({ x: 0, y: 0, w: b.w * s, h: b.h * s }, rect, p.ax, p.ay);
    expect(footprintClear(scaled, tx, ty, [inspector], 4)).toBe(true);
  });

  it("shrinks only as far as needed when the occluder blocks the full size", () => {
    const rect = { x: 0, y: 0, w: 400, h: 400 };
    // An anti-diagonal footprint runs into a top-right occluder at full size.
    const anti: FitRect[] = Array.from({ length: 10 }, (_, i) => ({ x: i * 10, y: 90 - i * 10, w: 12, h: 12 }));
    const p = fitPlacement(anti, rect, [{ x: 300, y: 0, w: 100, h: 100 }], 0);
    expect(p.clear).toBe(true);
    expect(p.scale).toBeLessThan(4);
    expect(p.scale).toBeGreaterThan(2.5);
  });

  it("goes below its usual least size rather than lie under a tall panel", () => {
    const rect = { x: 20, y: 20, w: 600, h: 440 };
    const view: FitRect[] = Array.from({ length: 12 }, (_, i) => ({ x: i * 50, y: 0, w: 50, h: 104 }));
    // 75 px between the panel and the controls at the foot.
    const over = [{ x: 0, y: 0, w: 640, h: 350 }, { x: 0, y: 425, w: 640, h: 62 }];
    const p = fitPlacement(view, rect, over, 14);
    expect(p.clear).toBe(true);
    expect(p.scale).toBeGreaterThan(0.4);
    expect(p.scale).toBeLessThan(0.5);
    // The engine's own second look keeps the size it was given.
    expect(fitPlacement(view, rect, over, 14, { minScale: 0.9 }).clear).toBe(false);
  });

  it("reports no clear placement when the occluder covers the rect", () => {
    const p = fitPlacement(diag, { x: 0, y: 0, w: 100, h: 100 }, [{ x: -10, y: -10, w: 200, h: 200 }], 0);
    expect(p.clear).toBe(false);
    expect(fitPlacement([], { x: 0, y: 0, w: 1, h: 1 }, [], 0).clear).toBe(true);
  });
});

describe("placement of what is in focus", () => {
  // A rocket seen from the side, as long as the view, with the part that is placed near its nose.
  const rocket: FitRect[] = Array.from({ length: 20 }, (_, i) => ({ x: i * 100, y: 0, w: 100, h: 60 }));
  const part: FitRect[] = [{ x: 300, y: 5, w: 500, h: 50 }];
  const view = { w: 900, h: 600 };
  const rect = { x: 40, y: 40, w: 820, h: 520 };

  it("keeps the size where the rest of the rocket can pass under the panel, and puts both clear of it", () => {
    const panel = { x: 590, y: 0, w: 310, h: 330 };
    const p = focusPlacement(part, rocket, rect, view, [panel], 4);
    expect(p).toMatchObject({ scale: 1, clear: true });
    const [tx, ty] = alignOffset(part[0]!, rect, p.ax, p.ay);
    expect(ty + 5).toBeGreaterThan(330);
    // The nose is nearer than the tail: more of what is behind the part is in the view.
    expect(tx + 300).toBeLessThan(900 - (tx + 800));
  });

  it("lies between the panel and the bar at the foot, with room to the panel and for a row of names over the bar", () => {
    const panel = { x: 590, y: 0, w: 310, h: 330 };
    const lies = (h: number, bar: number) => {
      const p = focusPlacement(part, rocket, { ...rect, h: h - 80 }, { w: 900, h }, [panel, { x: 100, y: bar, w: 700, h: h - bar }], 4);
      const top = alignOffset({ ...part[0]!, h: 50 * p.scale }, { ...rect, h: h - 80 }, p.ax, p.ay)[1] + 5 - 5 * p.scale;
      return { ...p, over: top - 330, under: bar - top - 60 * p.scale };
    };
    // With height to spare it is neither against the one nor far from the other.
    const roomy = lies(700, 640);
    expect(roomy.scale).toBe(1);
    expect(roomy.over).toBeGreaterThan(40);
    expect(roomy.under / roomy.over).toBeLessThan(3);
    // With little it is made smaller before it touches.
    const tight = lies(500, 430);
    expect(tight.scale).toBeGreaterThan(0.8);
    expect(tight.over).toBeGreaterThanOrEqual(9.9);
    expect(tight.under).toBeGreaterThanOrEqual(32.9);
  });

  it("covers the rest rather than the part when both have no room", () => {
    const panel = { x: 700, y: 0, w: 200, h: 600 };
    const p = focusPlacement(part, rocket, rect, view, [panel], 4);
    expect(p.clear).toBe(true);
    const [tx] = alignOffset({ x: 0, y: 0, w: 500 * p.scale, h: 50 * p.scale }, rect, p.ax, p.ay);
    expect(tx + 500 * p.scale).toBeLessThanOrEqual(696.01);
  });
});
