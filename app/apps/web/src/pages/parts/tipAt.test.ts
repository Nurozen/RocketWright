import { describe, expect, it } from "vitest";
import { covers, grown, hullOf, leadTo, tipAt } from "./tipAt.ts";

const stage = { w: 640, h: 510 };
const size = { w: 176, h: 34 };
const at = (x: number, y: number) => ({ x, y });
/** The sled's near wall in a window of 1280 x 800, and the plate under it. */
const WALL = hullOf([at(246, 189), at(462, 310), at(456, 374), at(249, 251), at(300, 260)]);
const clear = (p: { x: number; y: number }, face: ReturnType<typeof hullOf>) => !covers({ ...p, ...size }, face);

describe("where the words of what is pointed at stand", () => {
  it("is below and to the right of the pointer, where that is off the face", () => {
    expect(tipAt(at(100, 100), size, [], stage)).toEqual(at(116, 118));
    expect(tipAt(at(456, 372), size, WALL, { ...stage, w: 800 })).toEqual(at(456 + 16, 372 + 18));
    // No room to the right of it: straight below.
    expect(tipAt(at(456, 372), size, WALL, stage)).toEqual(at(456 - size.w / 2, 372 + 18));
  });
  it("is beside a face that is under the pointer, near it and on the canvas", () => {
    for (const p of [at(350, 290), at(300, 240), at(430, 330), at(250, 200)]) {
      const tip = tipAt(p, size, WALL, stage);
      expect(clear(tip, WALL), JSON.stringify(p)).toBe(true);
      const [dx, dy] = [Math.max(tip.x - p.x, p.x - tip.x - size.w, 0), Math.max(tip.y - p.y, p.y - tip.y - size.h, 0)];
      expect(Math.hypot(dx, dy)).toBeLessThan(200);
      expect(tip.x >= 4 && tip.y >= 4 && tip.x + size.w <= 636 && tip.y + size.h <= 506).toBe(true);
    }
  });
  it("has a line to the pointer where it was moved off the face, and none where it stands as a tooltip does", () => {
    for (const p of [at(350, 290), at(300, 240)]) {
      const tip = tipAt(p, size, WALL, stage);
      const from = leadTo(p, tip, size, WALL)!;
      expect(from.x >= tip.x && from.x <= tip.x + size.w && from.y >= tip.y && from.y <= tip.y + size.h).toBe(true);
    }
    const all = hullOf([at(-50, -50), at(700, -50), at(700, 600), at(-50, 600)]);
    expect(leadTo(at(300, 200), tipAt(at(300, 200), size, all, stage), size, all)).toBeNull();
    // An edge or a corner has no outline to keep clear of.
    expect(leadTo(at(456, 372), tipAt(at(456, 372), size, [], stage), size, [])).toBeNull();
  });
  it("is below the pointer again on a face that is all there is round it, and turns at the edges", () => {
    const all = hullOf([at(-50, -50), at(700, -50), at(700, 600), at(-50, 600)]);
    expect(tipAt(at(300, 200), size, all, stage)).toEqual(at(316, 218));
    expect(tipAt(at(600, 490), size, all, stage)).toEqual(at(600 - size.w - 12, 490 - size.h - 12));
  });
  it("has the ring round a hole clear of its rim on every side", () => {
    const rim = Array.from({ length: 24 }, (_, i) => at(362 + 9 * Math.cos((i * Math.PI) / 12), 246 + 4 * Math.sin((i * Math.PI) / 12)));
    const ring = grown(hullOf(rim), 4);
    const nearest = Math.min(...ring.flatMap((p) => rim.map((q) => Math.hypot(p.x - q.x, p.y - q.y))));
    expect(nearest).toBeGreaterThan(3);
    expect(Math.max(...ring.map((p) => p.x)) - Math.min(...ring.map((p) => p.x))).toBeCloseTo(26, 0);
  });
  it("knows an outline by its corners only", () => {
    expect(WALL).toHaveLength(4);
    expect(covers({ x: 246, y: 300, w: 60, h: 30 }, WALL)).toBe(false);
    expect(covers({ x: 300, y: 250, w: 5, h: 5 }, WALL)).toBe(true);
  });
});
