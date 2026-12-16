/** The page tab row too narrow for its tabs scrolls the active one into view (`Workspace.tsx`, shell.css). */
import { describe, expect, it } from "vitest";
import { scrollToShow } from "./Workspace.tsx";

describe("scrollToShow", () => {
  const row = { scrollLeft: 0, clientWidth: 300 };
  it("leaves a tab already in view where it is", () => {
    expect(scrollToShow(row, { offsetLeft: 20, offsetWidth: 80 }, 8)).toBe(0);
    expect(scrollToShow({ scrollLeft: 40, clientWidth: 300 }, { offsetLeft: 60, offsetWidth: 80 }, 8)).toBe(40);
  });

  it("brings a tab past the right edge in, with its padding", () => {
    expect(scrollToShow(row, { offsetLeft: 280, offsetWidth: 90 }, 8)).toBe(78);
  });

  it("brings a tab before the left edge in, never past the start", () => {
    expect(scrollToShow({ scrollLeft: 120, clientWidth: 300 }, { offsetLeft: 60, offsetWidth: 80 }, 8)).toBe(52);
    expect(scrollToShow({ scrollLeft: 120, clientWidth: 300 }, { offsetLeft: 4, offsetWidth: 80 }, 8)).toBe(0);
  });
});
