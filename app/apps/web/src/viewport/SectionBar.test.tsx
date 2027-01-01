/** The section plane's controls: what they say of a part the plane leaves whole. */
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { SectionBar } from "./SectionBar.tsx";

describe("the section bar", () => {
  const draw = (note?: string) => renderToStaticMarkup(<SectionBar value={0} min={-1} max={1} step={0.01} text="On the centre line" note={note} onChange={() => undefined} onCentre={() => undefined} />);

  it("says what is not cut, and nothing where the plane cuts all of it", () => {
    expect(draw("Light carrier shown whole")).toMatch(/data-testid="section-bar.note"[^>]*>Light carrier shown whole</);
    expect(draw()).not.toContain("section-bar.note");
  });
});
