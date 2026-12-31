import { describe, expect, it } from "vitest";
import { pageTo, toWhole } from "./Strip.tsx";

const items = [
  { start: 0, end: 90 },
  { start: 100, end: 190 },
  { start: 200, end: 290 },
  { start: 300, end: 390 },
];

describe("a row of labels with more than it has room for", () => {
  it("scrolls no further than has the label whole", () => {
    expect(toWhole({ at: 0, room: 200 }, items[1]!)).toBe(0);
    expect(toWhole({ at: 0, room: 200 }, items[2]!)).toBe(90);
    expect(toWhole({ at: 150, room: 200 }, items[1]!)).toBe(100);
    // One wider than the row starts at the row's start.
    expect(toWhole({ at: 0, room: 60 }, items[2]!)).toBe(200);
  });

  it("goes on by what did not fit", () => {
    expect(pageTo({ at: 0, room: 200 }, items, "after")).toBe(200);
    expect(pageTo({ at: 190, room: 200 }, items, "before")).toBe(0);
    expect(pageTo({ at: 300, room: 90 }, items, "before")).toBe(200);
    expect(pageTo({ at: 0, room: 60 }, items, "after")).toBe(100);
  });
});
