import { describe, expect, it } from "vitest";
import { runOf, toHave } from "./Strip.tsx";

const items = [
  { start: 0, end: 90 },
  { start: 100, end: 190 },
  { start: 200, end: 290 },
  { start: 300, end: 390 },
];

describe("a row of labels with more than it has room for", () => {
  it("shows the whole labels that fit from where it is laid", () => {
    expect(runOf(items, 200, { at: 0, way: "after" })).toEqual({ first: 0, last: 1 });
    expect(runOf(items, 200, { at: 1, way: "after" })).toEqual({ first: 1, last: 2 });
    expect(runOf(items, 200, { at: 3, way: "before" })).toEqual({ first: 2, last: 3 });
  });

  it("leaves no room empty that another label would fill", () => {
    // Laid from the last, there is nothing after it: the ones before come in.
    expect(runOf(items, 200, { at: 3, way: "after" })).toEqual({ first: 2, last: 3 });
    expect(runOf(items, 300, { at: 0, way: "before" })).toEqual({ first: 0, last: 2 });
    for (const at of items.keys())
      for (const way of ["before", "after"] as const) {
        const { first, last } = runOf(items, 300, { at, way });
        expect(last - first).toBe(2);
      }
  });

  it("shows one label where none fits whole", () => {
    expect(runOf(items, 60, { at: 2, way: "after" })).toEqual({ first: 2, last: 2 });
    expect(runOf(items, 60, { at: 9, way: "after" })).toEqual({ first: 3, last: 3 });
  });

  it("moves only for a label that is not in it", () => {
    const now = { at: 1, way: "after" } as const;
    const run = runOf(items, 200, now);
    expect(toHave(run, 2, now)).toBe(now);
    expect(toHave(run, 0, now)).toEqual({ at: 0, way: "after" });
    expect(toHave(run, 3, now)).toEqual({ at: 3, way: "before" });
  });
});
