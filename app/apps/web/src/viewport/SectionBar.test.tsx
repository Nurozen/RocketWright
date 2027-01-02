/** The section plane's controls: what they say of a part the plane leaves whole. */
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { SectionBar, shownWhole } from "./SectionBar.tsx";

describe("the section bar", () => {
  const draw = (note?: string) => renderToStaticMarkup(<SectionBar value={0} min={-1} max={1} step={0.01} text="On the centre line" note={note} onChange={() => undefined} onCentre={() => undefined} />);

  it("says what is not cut, and nothing where the plane cuts all of it", () => {
    expect(draw("Light carrier shown whole")).toMatch(/data-testid="section-bar.note"[^>]*>Light carrier shown whole</);
    expect(draw()).not.toContain("section-bar.note");
  });

  it("names every part left whole, the one being placed first", () => {
    const names = new Map([["tube", "Payload tube"], ["strip", "Light strip"], ["carrier", "Light carrier"], ["led", "LED light"], ["led_aft", "LED light"]]);
    expect(shownWhole("carrier", ["carrier"], [], names)).toBe("Light carrier shown whole");
    expect(shownWhole("carrier", ["strip", "carrier"], [], names)).toBe("Light carrier and Light strip shown whole");
    expect(shownWhole("carrier", ["led_aft", "led", "strip", "carrier"], [], names)).toBe("Light carrier, Light strip and LED light shown whole");
    // What is not in the view is not said to be there.
    expect(shownWhole("carrier", ["strip", "carrier"], ["strip"], names)).toBe("Light carrier shown whole");
    expect(shownWhole("carrier", ["carrier"], ["carrier"], names)).toBeUndefined();
  });

  it("leaves out what lies beyond the ends of a close view", () => {
    const names = new Map([["carrier", "Light carrier"], ["chute", "Parachute"]]);
    const at: Record<string, readonly [number, number]> = { carrier: [0.2, 0.5], chute: [0.9, 1.1] };
    const said = (span: readonly [number, number] | null) => shownWhole("carrier", ["carrier", "chute"], [], names, { span, extent: (id) => at[id] ?? null });
    expect(said([0.1, 0.8])).toBe("Light carrier shown whole");
    // A sliver of it at the edge is there to be seen.
    expect(said([0.1, 0.92])).toBe("Light carrier and Parachute shown whole");
    // From the nose there is no such end.
    expect(said(null)).toBe("Light carrier and Parachute shown whole");
  });
});
