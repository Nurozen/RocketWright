import { afterEach, describe, expect, it } from "vitest";
import { fmtWhen } from "../pages/results/model.ts";
import { formatDate } from "./format.ts";

const home = process.env["TZ"];
afterEach(() => {
  process.env["TZ"] = home;
});

describe("the day of a step", () => {
  it("is the person's own, as the Results page has it, not the one in Greenwich", () => {
    // Ten to seven in the evening in Anchorage, and four minutes to noon in Auckland.
    for (const [zone, iso, day] of [
      ["America/Anchorage", "2027-01-01T03:50:00Z", "Dec 31, 2026"],
      ["Pacific/Auckland", "2026-10-14T22:56:00Z", "Oct 15, 2026"],
      ["UTC", "2027-01-01T03:50:00Z", "Jan 1, 2027"],
    ] as const) {
      process.env["TZ"] = zone;
      expect(formatDate(iso), zone).toBe(day);
      expect(fmtWhen(iso).startsWith(`${day}, `), zone).toBe(true);
    }
    expect(formatDate("not a date")).toBe("");
  });
});
