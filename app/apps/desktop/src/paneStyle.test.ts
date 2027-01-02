import { describe, expect, it } from "vitest";
import { PANE_STYLE, stylePane } from "./paneStyle.ts";

describe("the agent pane's own style", () => {
  it("goes into each document the pane loads, and one that is gone by then is no error", async () => {
    const put: string[] = [];
    let ready = (): void => undefined;
    let gone = false;
    stylePane({
      on: (_, listener) => void (ready = listener),
      insertCSS: (css) => (put.push(css), gone ? Promise.reject(new Error("the frame is gone")) : Promise.resolve("key")),
    });
    expect(put).toEqual([]);
    ready();
    gone = true;
    ready();
    await Promise.resolve();
    expect(put).toEqual([PANE_STYLE, PANE_STYLE]);
  });

  it("lets a tool's row wrap, and cuts nothing in it", () => {
    expect(PANE_STYLE).toContain("white-space: normal");
    expect(PANE_STYLE).not.toMatch(/ellipsis|nowrap|hidden/);
    // "Edit part · Added Flats": in one text there is no gap between the two, and Lecturn's summary starts with its dot.
    expect(PANE_STYLE).toMatch(/summary"\]::before \{\s*content: " ";/);
  });

  it("leaves the composer as the pages' mockups have it but in a low window", () => {
    const low = PANE_STYLE.indexOf("@media (max-height: 780px)");
    expect(low).toBeGreaterThan(0);
    expect(PANE_STYLE.slice(0, low)).not.toMatch(/composer|message/);
  });
});
