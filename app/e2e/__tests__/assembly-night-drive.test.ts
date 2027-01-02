/** The `s-assembly-night` drive refuses to capture a page that is not in the state its surface describes. */
import { describe, expect, it } from "vitest";
import { surfaceScript } from "../bar/visual.ts";
import { requireNight, type NightState } from "../capture/surfaces/s-assembly-night.ts";

const right: NightState = { tab: "Assembly", view: "iso", section: false, look: "night", choices: ["Studio", "Night"], chosen: "Night", brightness: "70%", note: "A picture, not a brightness calculation", lamps: 4, notDrawn: "", labels: [], panel: false, room: 12 };

describe("the Night look's drive", () => {
  it("takes the page as its surface describes it, and throws on anything else", () => {
    const need = (s: NightState) => () => requireNight(s);
    expect(need(right)).not.toThrow();
    const wrong: [Partial<NightState>, string][] = [
      [{ tab: "Parts" }, "the open tab is Parts"],
      [{ section: true }, "the rocket is cut"],
      [{ view: "side" }, "seen from side"],
      [{ look: "studio" }, "the look is studio"],
      [{ chosen: "Studio" }, "the switch has Studio on"],
      [{ choices: [] }, "of none"],
      [{ notDrawn: "light_strip" }, "drawn: light_strip"],
      [{ lamps: 0 }, "0 of the rocket's lights are on"],
      [{ labels: ["Nose cone"] }, "names Nose cone"],
      [{ panel: true }, "the part panel is over the rocket"],
      [{ room: -220 }, "-220 px from the edge"],
      [{ brightness: "" }, 'the brightness is ""'],
      [{ note: "" }, 'its note ""'],
    ];
    for (const [change, says] of wrong) expect(need({ ...right, ...change }), says).toThrow(says);
  });

  it("exists", () => expect(surfaceScript("s-assembly-night")).not.toBeNull());
});
