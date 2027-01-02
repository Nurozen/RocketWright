import { describe, expect, it } from "vitest";
import { boxMesh } from "../../viewport/topoFixture.ts";
import { sectionPicture } from "./section.ts";

const block = boxMesh([0, 0, 0], [100, 20, 10], "Block");
const near = (a: readonly number[], b: readonly number[]) => a.every((x, i) => Math.abs(x - b[i]!) < 1e-6);

describe("the section of a step's work", () => {
  it("cuts across the longest way, through the middle of what the step made, and hatches what is solid", () => {
    const top = block.mesh.faces.findIndex((f) => f.name === "Block/z1");
    const s = sectionPicture([block], (_, f) => f === top)!;
    expect([s.axis, s.at, s.box]).toEqual(["X", 50, { min: [0, 0], max: [20, 10] }]);
    const own = s.lines.filter((l) => l.own);
    expect(own.length).toBeGreaterThan(0);
    expect(own.every((l) => l.a[1] === 10 && l.b[1] === 10)).toBe(true);
    // All around: 20 + 10 + 20 + 10.
    expect(s.lines.reduce((sum, l) => sum + Math.hypot(l.a[0] - l.b[0], l.a[1] - l.b[1]), 0)).toBeCloseTo(60);
    expect(s.hatch.length).toBeGreaterThan(10);
    for (const [a, b] of s.hatch) for (const p of [a, b]) expect(p[0] > -1e-6 && p[0] < 20 + 1e-6 && p[1] > -1e-6 && p[1] < 10 + 1e-6).toBe(true);
    expect(s.hatch.some(([a, b]) => near(a, b))).toBe(false);
  });

  it("leaves a hole open", () => {
    const tube = [block, boxMesh([-1, 5, 3], [101, 15, 7], "Hole")];
    const s = sectionPicture(tube, (body) => body === "Hole")!;
    const inside = s.hatch.some(([a, b]) => {
      const m = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2] as const;
      return m[0] > 5.5 && m[0] < 14.5 && m[1] > 3.5 && m[1] < 6.5;
    });
    expect(inside).toBe(false);
  });

  it("is none where the step made nothing that a cut across meets", () => {
    expect(sectionPicture([block], () => false)).toBeNull();
    const end = block.mesh.faces.findIndex((f) => f.name === "Block/x1");
    expect(sectionPicture([block], (_, f) => f === end)).toBeNull();
  });
});
