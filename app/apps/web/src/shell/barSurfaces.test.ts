import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { BAR_PAGES, BAR_SURFACES, isBarSurface } from "./model.ts";

describe("?surface= table", () => {
  it("names exactly the surfaces in tests/bar/surfaces.json", () => {
    const spec = JSON.parse(readFileSync(new URL("../../../../../tests/bar/surfaces.json", import.meta.url), "utf8")) as Record<string, unknown>;
    expect(Object.keys(BAR_SURFACES).sort()).toEqual(Object.keys(spec).sort());
  });

  it("starts every component-export surface on Assembly; Fabricate is reached by its tab, never a bar page", () => {
    const fab = Object.entries(BAR_SURFACES).filter(([id]) => id.startsWith("s-fab-") || id === "s-quick-export");
    expect(fab.map(([id]) => id).sort()).toEqual(["s-fab-bed", "s-fab-files", "s-fab-outline", "s-fab-result", "s-fab-step", "s-fab-warning", "s-quick-export"]);
    for (const [, page] of fab) expect(BAR_PAGES[page]).toEqual({ tab: "design", local: "assembly" });
    expect(Object.values(BAR_PAGES).map((p) => p.local)).not.toContain("fabricate");
  });

  it("does not take a page id for a surface", () => {
    expect(isBarSurface("s-welcome")).toBe(true);
    expect(isBarSurface("01")).toBe(false);
    expect(isBarSurface(null)).toBe(false);
  });
});
