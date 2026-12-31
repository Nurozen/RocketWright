import { describe, expect, it } from "vitest";
import { fighting } from "./fights.ts";
import { sketchFields, type SketchFields } from "./model.ts";

const many = sketchFields({
  constraints: Array.from({ length: 21 }, (_, i) => ({ id: `k${i}`, type: "horizontal", of: ["l"] })),
  dimensions: [...Array.from({ length: 9 }, (_, i) => ({ id: `d${i}`, type: "length", of: ["l"], value: "1 mm" })), { id: "d9", type: "length", of: ["l"], driven: true }],
});
const ids = (f: SketchFields) => [...f.constraints, ...f.dimensions].map((x) => x.id);
/** A solver that fails while all of these are said, and how often it was asked. */
const solver = (...sets: string[][]) => {
  const me = { asked: 0, fails: async (f: SketchFields) => (me.asked++, sets.some((s) => s.every((id) => ids(f).includes(id)))) };
  return me;
};

describe("which of a sketch's constraints fight", () => {
  it("finds what the one that is named stands against, in few questions", async () => {
    const s = solver(["k3", "k17", "d5"]);
    expect(await fighting(many, ["d5"], s.fails)).toEqual(["k3", "k17", "d5"]);
    // By itself, when it needs no other.
    expect(await fighting(many, ["k8"], solver(["k8"]).fails)).toEqual(["k8"]);
    expect(s.asked).toBeLessThan(30);
  });
  it("keeps to the one that is named where two things are wrong", async () => {
    expect(await fighting(many, ["k20"], solver(["k1", "k2"], ["k7", "k20"]).fails)).toEqual(["k7", "k20"]);
  });
  it("never leaves out one that only shows what it measures, and stops when nobody asks any more", async () => {
    expect(await fighting(many, ["k1"], async (f) => (expect(ids(f)).toContain("d9"), ids(f).includes("k1")))).toEqual(["k1"]);
    expect(await fighting(many, ["k1"], async () => null)).toBeNull();
  });
});
