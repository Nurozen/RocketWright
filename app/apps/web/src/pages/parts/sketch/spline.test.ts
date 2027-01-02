import { describe, expect, it } from "vitest";
import type { P2 } from "./model.ts";
import { splineRun, splineThrough } from "./spline.ts";

const near = (a: readonly P2[], b: readonly (readonly number[])[]): void => a.forEach((p, i) => p.forEach((v, k) => expect(v).toBeCloseTo(b[i]![k]!, 9)));
const FOUR: P2[] = [[0, 0], [10, 0], [12, 10], [30, 12]];

describe("the curve through points", () => {
  // The numbers are the CAD worker's own answers for these four points.
  it("is the one the CAD worker draws", () => {
    const made = splineThrough(FOUR);
    expect(made).toHaveLength(3);
    const [first, second, third] = made;
    near(first!, [[0, 0], [4.152488423454199, -0.983175003335042], [8.3049768469084, -1.966350006670084], [10, 0]]);
    near(second!, [[10, 0], [11.728591226721129, 2.005291410912812], [10.901418572265156, 7.078088832230954], [12, 10]]);
    near(third!, [[12, 10], [13.950978596419304, 15.18904289207759], [21.975489298209652, 13.594521446038794], [30, 12]]);
  });

  it("goes round without a corner when it is closed, as the worker's does", () => {
    const all = splineThrough(FOUR, true);
    expect(all).toHaveLength(4);
    near(all[0]!, [[0, 0], [1.8192483180801482, -1.0722754032968531], [7.847146975672013, -1.982735369772105], [10, 0]]);
    near(all[3]!, [[30, 12], [32.18196712294569, 8.618608878885718], [-5.878171210778312, 3.4646278592341013], [0, 0]]);
  });

  it("is a straight line between two points, and nothing through one", () => {
    expect(splineRun([[0, 0], [9, 3]]).every(([x, y]) => Math.abs(x - 3 * y) < 1e-9)).toBe(true);
    expect(splineRun([[0, 0]])).toEqual([]);
  });
});
