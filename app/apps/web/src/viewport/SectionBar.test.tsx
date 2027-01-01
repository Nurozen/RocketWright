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
});
