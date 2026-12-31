import { describe, expect, it } from "vitest";
import { moreIn, restingEnd, restingScroll } from "./scrollCue.ts";

const starts = Array.from({ length: 16 }, (_, i) => i * 36);
const show = (row: number, at: number, edge = { top: 0, bottom: 0 }) => restingScroll({ at, room: 222, starts, top: row * 36, bottom: row * 36 + 36, edge });

describe("a list that scrolls to a row", () => {
  it("stays where it is while the row is in sight", () => {
    expect(show(3, 0)).toBe(0);
    expect(show(5, 0)).toBe(0);
  });
  it("comes to rest with a whole row at its top", () => {
    for (const at of [0, 164, 354]) for (const row of starts.keys()) {
      const to = show(row, at);
      if (to !== at) expect(to % 36).toBe(0);
      expect(row * 36).toBeGreaterThanOrEqual(to - 1);
      expect(row * 36 + 36).toBeLessThanOrEqual(to + 222 + 1);
    }
  });
  it("keeps the row clear of what lies over the list's end", () => {
    const to = show(9, 0, { top: 0, bottom: 34 });
    expect(to % 36).toBe(0);
    expect(9 * 36 + 36).toBeLessThanOrEqual(to + 222 - 34);
    expect(show(2, 216, { top: 34, bottom: 0 })).toBeLessThanOrEqual(2 * 36 - 34);
  });
});

it("leaves room under the last row for a whole one at the top", () => {
  expect(restingEnd({ room: 700, all: 610, starts })).toBe(0);
  for (const room of [150, 222, 446]) {
    const all = 610 + restingEnd({ room, all: 610, starts });
    expect((all - room) % 36).toBe(0);
    expect(all - 610).toBeLessThan(36);
  }
});

it("names the ends that hide something", () => {
  const el = { scrollLeft: 0, scrollTop: 0, clientWidth: 100, clientHeight: 100, scrollWidth: 100, scrollHeight: 300 };
  expect(moreIn(el, "x")).toEqual({ before: false, after: false });
  expect(moreIn(el, "y")).toEqual({ before: false, after: true });
  expect(moreIn({ ...el, scrollTop: 50 }, "y")).toEqual({ before: true, after: true });
  expect(moreIn({ ...el, scrollTop: 200 }, "y")).toEqual({ before: true, after: false });
});
