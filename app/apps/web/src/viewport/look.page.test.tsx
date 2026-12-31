// @vitest-environment jsdom
/** The switch between Studio and Night over the view, and Night's brightness. No GPU: what is drawn is the Playwright spec's. */
import { act } from "react";
import * as THREE from "three/webgpu";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { createAppStore } from "../state/store.ts";
import { viewOptionsOf } from "../state/slices/ui.ts";
import { browserDoubles, click, settle } from "../pages/parts/pageHarness.tsx";
import { byTestId as q, renderInto, unmountAll } from "../testing/render.tsx";
import { AssemblyViewport } from "./AssemblyViewport.tsx";
import type { EngineState } from "./engine.ts";
import { PRESET_LOOKS } from "./materials.ts";
import { RW_LOOKS } from "./placed-parts.ts";
import { AssemblyModel } from "./scene.ts";

const base: EngineState = { view: "iso", explode: 0, section: false, showInternals: false, shadows: true, hidden: [], selected: [] };

function model(lit: boolean): AssemblyModel {
  const scene = new THREE.Group();
  const node = new THREE.Group();
  node.name = "strip";
  node.userData["rw_type"] = "part";
  const mesh = new THREE.Mesh(new THREE.BoxGeometry(0.1, 0.01, 0.01));
  mesh.geometry.clearGroups();
  mesh.userData[RW_LOOKS] = [{ ...PRESET_LOOKS.composite_white, ...(lit ? { emission: "#ffffff", emissionStrength: 3 } : {}) }];
  node.add(mesh);
  scene.add(node);
  return new AssemblyModel(scene);
}

async function show(state: Partial<EngineState>, lit = true, props: Partial<Parameters<typeof AssemblyViewport>[0]> = {}) {
  const onLook = vi.fn<NonNullable<Parameters<typeof AssemblyViewport>[0]["onLook"]>>();
  await renderInto(<AssemblyViewport state={{ ...base, ...state }} evaluated={null} glbDeps={{} as never} buildModel={() => model(lit)} onLook={onLook} {...props} />);
  await settle(60);
  return onLook;
}
const look = () => q("viewport")!.dataset["look"];

beforeAll(browserDoubles);
afterEach(unmountAll);

describe("the looks of the view", () => {
  it("are a choice of two, and a rocket with no light of its own has only the studio", async () => {
    const onLook = await show({ look: "studio" });
    expect(look()).toBe("studio");
    expect(["studio", "night"].map((l) => q(`look.${l}`)!.getAttribute("aria-checked"))).toEqual(["true", "false"]);
    expect(q("brightness-bar")).toBeNull();
    await click(q("look.night"));
    expect(onLook).toHaveBeenLastCalledWith({ look: "night" });
    await act(async () => unmountAll());
    await show({ look: "night" }, false);
    expect(look()).toBe("studio");
    expect(q("look")).toBeNull();
  });

  it("say of Night how bright it is, and that it is a picture", async () => {
    const onLook = await show({ look: "night", brightness: 0.7 });
    expect(look()).toBe("night");
    const slider = q("brightness-bar.value") as HTMLInputElement;
    expect([slider.value, slider.getAttribute("aria-valuetext")]).toEqual(["70", "70%"]);
    expect(document.getElementById(slider.getAttribute("aria-describedby")!)!.textContent).toBe("A picture, not a brightness calculation");
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(slider, "35");
      slider.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(onLook).toHaveBeenLastCalledWith({ brightness: 0.35 });
  });

  it("make room for the panel that places a part, and stay as they were", async () => {
    await show({ look: "night" }, true, { mate: { armed: false, on: null, skip: new Set(), words: () => "", onPick: () => undefined } });
    expect(look()).toBe("night");
    expect([q("look"), q("brightness-bar")]).toEqual([null, null]);
  });

  it("are the view's own: neither the project nor the next launch has them", () => {
    const { ui } = createAppStore().getState();
    expect([ui.look, ui.brightness]).toEqual(["studio", 0.7]);
    const store = createAppStore();
    store.getState().ui.setView({ look: "night", brightness: 4 });
    expect([store.getState().ui.look, store.getState().ui.brightness]).toEqual(["night", 1]);
    store.getState().ui.setView({ brightness: Number.NaN });
    expect(store.getState().ui.brightness).toBe(1);
    expect(Object.keys(viewOptionsOf(store.getState().ui)!)).toEqual(["view", "explode", "section", "showInternals", "shadows"]);
  });
});
