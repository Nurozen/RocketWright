/** The `s-assembly-custom` drive refuses to capture a page that is not in the state its surface describes. */
import { describe, expect, it } from "vitest";
import { surfaceScript } from "../bar/visual.ts";
import { requirePlaced, type PlacedState } from "../capture/surfaces/s-assembly-custom.ts";

const right: PlacedState = {
  tab: "Assembly",
  view: "side",
  section: true,
  selected: "carrier",
  row: "carrier",
  custom: ["carrier", "sled"],
  built: ["carrier", "sled"],
  notDrawn: "",
  panel: { part: "carrier", on: "Clear payload tube · middle", offset: "0 mm", rotation: "0°", fit: "Fit in bore Fits", interference: "Interference None", accept: true, cancel: true },
  status: { interference: "No interference", tone: "good", mass: "Mass 1 g", cg: "CG 1 mm", stability: "Stability 1 cal" },
};

describe("the custom part's drive", () => {
  it("takes the page as its surface describes it, and throws on anything else", () => {
    const need = (s: PlacedState) => () => requirePlaced(s, "carrier", ["carrier", "sled"]);
    expect(need(right)).not.toThrow();
    // An overlap is a result too.
    expect(need({ ...right, status: { ...right.status!, tone: "bad" } })).not.toThrow();
    const wrong: [Partial<PlacedState>, string][] = [
      [{ tab: "Components" }, "the open tab is Components"],
      [{ section: false }, "the rocket is not cut"],
      [{ view: "iso" }, "seen from iso"],
      [{ row: "sled" }, "sled in the tree, not carrier"],
      [{ custom: ["carrier"] }, "marked Custom are carrier"],
      [{ built: ["carrier"] }, "not every custom part is built and drawn: sled"],
      [{ notDrawn: "light_strip" }, "drawn: light_strip"],
      [{ panel: null }, "the Placement panel is closed"],
      [{ panel: { ...right.panel!, on: "" } }, 'says on ""'],
      [{ panel: { ...right.panel!, accept: false } }, "has no tick or no cross"],
      [{ status: null }, "the status line does not give the mass"],
      [{ status: { ...right.status!, tone: "wait", interference: "Checking interference" } }, "no result of the interference check: Checking interference"],
    ];
    for (const [change, says] of wrong) expect(need({ ...right, ...change }), says).toThrow(says);
  });

  it("exists", () => expect(surfaceScript("s-assembly-custom")).not.toBeNull());
});
