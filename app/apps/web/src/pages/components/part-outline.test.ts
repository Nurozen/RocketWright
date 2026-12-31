/** The selection outline of a custom part in the profile: the box of its solid where the model puts each copy. */
import type { schema } from "@rw/contracts";
import { describe, expect, it } from "vitest";
import { iconFor, kindIcon } from "../assembly/ComponentTree.tsx";
import { partOutlines } from "./part-outline.ts";
import type { Frame } from "./profile-geometry.ts";

/** One pixel per millimetre, the origin at (500, 500). */
const FRAME: Frame = { width: 1000, height: 1000, h0: -0.5, h1: 0.5, v0: -0.5, v1: 0.5, scale: 1000 };
const SOLID = { bodies: 1, min: [0.005, -0.01, -0.005], max: [0.045, 0.01, 0.005] };

const part = (shape: object = {}, over: object = {}) =>
  ({ id: "sled", name: "Sled", x_fore: 0.1, x_aft: 0.14, radial: 0, roll: 0, instances: [{ index: 0, offset: [0, 0, 0], roll: 0 }], shape: { type: "part", document: "sled", status: "current", solid: SOLID, ...shape }, ...over }) as unknown as schema.EvalComponent;

const box = (points: readonly [number, number][]) => [Math.min(...points.map((p) => p[0])), Math.min(...points.map((p) => p[1])), Math.max(...points.map((p) => p[0])), Math.max(...points.map((p) => p[1]))].map((v) => Math.round(v * 10) / 10);

describe("the outline of a selected custom part", () => {
  it("is its solid's box at its station, in every view", () => {
    expect(partOutlines(part(), FRAME, "side").map(box)).toEqual([[600, 495, 640, 505]]);
    expect(partOutlines(part(), FRAME, "top").map(box)).toEqual([[600, 490, 640, 510]]);
    expect(partOutlines(part(), FRAME, "front").map(box)).toEqual([[490, 495, 510, 505]]);
  });

  it("follows the mount, and there is one for each copy", () => {
    // Laid on a face 20 mm above the axis; the second copy is on the far side.
    const mount = { on: "bay", at: "f1/z1", face: true, status: "current", pose: { at: [0.2, 0, 0.02], turn: [[1, 0, 0], [0, 1, 0], [0, 0, 1]] } };
    const two = [0, Math.PI].map((roll, index) => ({ index, offset: [0, 0, 0], roll }));
    expect(partOutlines(part({ mount }, { instances: two }), FRAME, "side").map(box)).toEqual([
      [705, 475, 745, 485],
      [705, 515, 745, 525],
    ]);
  });

  it("is not drawn for a part that is not built", () => {
    expect(partOutlines(part({ status: "pending", solid: null }), FRAME, "side")).toEqual([]);
  });

  it("goes with an icon of its own in the tree", () => {
    expect([kindIcon("part"), iconFor(part())]).toEqual(["part", "part"]);
  });
});
