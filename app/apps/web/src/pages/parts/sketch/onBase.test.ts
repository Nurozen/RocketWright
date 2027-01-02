import { describe, expect, it } from "vitest";
import { slab } from "../slabMeshes.ts";
import { axesOf } from "./frame.ts";
import { outlineOn } from "./onBase.ts";

const said = (s: { a: readonly number[]; b: readonly number[] }) => [s.a, s.b].map((p) => p.map((v) => Math.round(v * 1000) / 1000 + 0).join()).toSorted().join(" ");

describe("the part behind a sketch", () => {
  const bodies = [{ body: "f4", mesh: slab() }];
  it("has its straight edges where they are seen on the sketch's plane, each once", () => {
    const top = outlineOn(bodies, axesOf({ origin_mm: [10, 0, 4], x: [1, 0, 0], y: [0, 1, 0], normal: [0, 0, 1] }));
    expect(top.map(said).toSorted()).toEqual(["-10,0 -10,40", "-10,0 30,0", "-10,40 30,40", "30,0 30,40"]);
    const front = outlineOn(bodies, axesOf({ origin_mm: [0, 0, 0], x: [1, 0, 0], y: [0, 0, 1], normal: [0, -1, 0] }));
    expect(front.map(said).toSorted()).toEqual(["0,0 0,4", "0,0 40,0", "0,4 40,4", "40,0 40,4"]);
  });
});
