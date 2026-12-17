// @vitest-environment jsdom
/**
 * The previews' toolbar row: Units stay millimetres under a Fabricate
 * preview, and the control says so and why, to the eye (tooltip) and to a
 * screen reader (its name), rather than reading as a dimmed control.
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { createAppStore, type AppStore } from "../../state/store.ts";
import { PreviewToolbar } from "./PreviewToolbar.tsx";
import { createPreviewUi } from "./previewUi.ts";
import { KIT_COMPONENTS } from "./fixtures.ts";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

function store(format: "dxf" | "stl"): AppStore {
  const s = createAppStore({ loadWasm: async () => ({ coreVersion: () => "0.0.0-test" }) as never });
  s.setState((st) => ({ ...st, project: { ...st.project, projectId: "p", connection: "open", snapshot: { evaluated: { model_hash: "h1", components: KIT_COMPONENTS } } as never } }));
  s.getState().fabricate.setComponents(["ring_fwd"]);
  s.getState().fabricate.setPanel({ format });
  s.getState().fabricate.setView("preview");
  return s;
}

let root: Root | null = null;
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
  document.body.replaceChildren();
});

async function mount(s: AppStore): Promise<HTMLElement> {
  const host = document.createElement("div");
  document.body.append(host);
  await act(async () => {
    root = createRoot(host);
    root.render(<PreviewToolbar store={s} ui={createPreviewUi()} />);
  });
  return document.querySelector<HTMLElement>('[data-testid="toolbar.units"]')!;
}

describe("the previews' Units", () => {
  it("in the outline view: locked to mm, and the tooltip and accessible name say why", async () => {
    const units = await mount(store("dxf"));
    expect(units.textContent).toBe("mm");
    expect(units.getAttribute("aria-disabled")).toBe("true");
    // Not a disabled button: those show no tooltip and are skipped by the keyboard.
    expect((units as HTMLButtonElement).disabled).toBe(false);
    expect(units.title).toBe("Units locked to mm: outlines are drawn 1:1 in millimetres");
    expect(units.getAttribute("aria-label")).toBe("Units locked to mm: outlines are drawn 1:1 in millimetres");
    // It offers no list it cannot open.
    expect(units.hasAttribute("aria-haspopup")).toBe(false);
  });

  it("in the 3D preview: locked to mm the same way, with its own reason", async () => {
    const units = await mount(store("stl"));
    expect(units.textContent).toBe("mm");
    expect(units.getAttribute("aria-disabled")).toBe("true");
    expect(units.title).toBe("Units locked to mm: exported parts are measured in millimetres");
    expect(units.getAttribute("aria-label")).toContain("exported parts are measured in millimetres");
    expect(units.hasAttribute("aria-haspopup")).toBe(false);
  });
});
