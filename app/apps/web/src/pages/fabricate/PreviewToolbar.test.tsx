// @vitest-environment jsdom
/**
 * The previews' toolbar row: Units stay millimetres under a Fabricate
 * preview, and the control says so and why, to the eye (tooltip) and to a
 * screen reader (its name), rather than reading as a dimmed control.
 */
import { afterEach, describe, expect, it } from "vitest";
import type { AppStore } from "../../state/store.ts";
import { byTestId, renderInto, unmountAll } from "../../testing/render.tsx";
import { PreviewToolbar } from "./PreviewToolbar.tsx";
import { createPreviewUi } from "./previewUi.ts";
import { storeWith } from "./fixtures.ts";

function store(format: "dxf" | "stl"): AppStore {
  const s = storeWith();
  s.getState().fabricate.setComponents(["ring_fwd"]);
  s.getState().fabricate.setPanel({ format });
  s.getState().fabricate.setView("preview");
  return s;
}

afterEach(unmountAll);

async function mount(s: AppStore): Promise<HTMLElement> {
  await renderInto(<PreviewToolbar store={s} ui={createPreviewUi()} />);
  return byTestId("toolbar.units")!;
}

describe("the previews' Units", () => {
  it.each([
    { view: "the outline view", format: "dxf", why: "outlines are drawn 1:1 in millimetres" },
    { view: "the 3D preview", format: "stl", why: "exported parts are measured in millimetres" },
  ] as const)("in $view: locked to mm, and the tooltip and accessible name say why", async ({ format, why }) => {
    const units = await mount(store(format));
    expect(units.textContent).toBe("mm");
    expect(units.getAttribute("aria-disabled")).toBe("true");
    // Not a disabled button: those show no tooltip and are skipped by the keyboard.
    expect((units as HTMLButtonElement).disabled).toBe(false);
    expect(units.title).toBe(`Units locked to mm: ${why}`);
    expect(units.getAttribute("aria-label")).toBe(`Units locked to mm: ${why}`);
    // It offers no list it cannot open.
    expect(units.hasAttribute("aria-haspopup")).toBe(false);
  });
});
