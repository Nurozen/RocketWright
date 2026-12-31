// @vitest-environment jsdom
/** What the camera does when Night goes on and off. No GPU: the camera and the model are all there is to it. */
import * as THREE from "three/webgpu";
import { describe, expect, it } from "vitest";
import { litSurroundings, ViewportEngine, type EngineState } from "./engine.ts";
import { glow, plain, rocket } from "./nightFixture.ts";

const base: EngineState = { view: "iso", explode: 0, section: false, showInternals: false, shadows: true, hidden: [], selected: [], look: "studio" };

function view(lit = true) {
  const engine = new ViewportEngine(document.createElement("canvas"));
  engine.setModel(rocket(4, [plain, lit ? glow : plain], "clear_polycarbonate"));
  engine.resize(900, 690);
  let state = base;
  const set = (s: Partial<EngineState>) => engine.setState((state = { ...state, ...s }));
  set({});
  const spot = (x: number) => engine.project(new THREE.Vector3(x, 0, 0));
  return {
    engine,
    set,
    /** How long the clear tube is on screen (px), and its middle. */
    tube: () => Math.hypot(spot(0.5).x - spot(0.2).x, spot(0.5).y - spot(0.2).y),
    middle: () => spot(0.35),
    pose: () => [...engine.camera.position.toArray(), ...engine.camera.projectionMatrix.toArray(), ...engine.camera.quaternion.toArray()],
  };
}

describe("the view when Night goes on", () => {
  it("is on the lit parts and what they shine through, and the studio's comes back to the digit", () => {
    const v = view();
    expect(litSurroundings(v.engine.model!).sort()).toEqual(["strip", "tube"]);
    const studio = v.pose();
    const before = v.tube();
    v.set({ look: "night" });
    expect(v.tube()).toBeGreaterThan(1.1 * before);
    expect(Math.abs(v.middle().x - 450)).toBeLessThan(150);
    expect(Math.abs(v.middle().y - 345)).toBeLessThan(120);
    const night = v.pose();
    // Neither the brightness, a selection nor a hidden light is a reason to move.
    v.set({ brightness: 0.2, selected: ["tube"] });
    v.set({ hidden: ["strip"] });
    expect(v.pose()).toEqual(night);
    v.set({ look: "studio", hidden: [], selected: [] });
    expect(v.pose()).toEqual(studio);
  });

  it("stays the person's own where they had moved it, on the way there and back", () => {
    const v = view();
    v.engine.setCamera([-0.4, -0.9, 0.5], [0.3, 0, 0]);
    const mine = v.pose();
    v.set({ look: "night" });
    expect(v.pose()).toEqual(mine);
    v.set({ look: "studio" });
    expect(v.pose()).toEqual(mine);
    // Moved at Night, it is theirs in the studio too.
    v.set({ view: "side" });
    v.set({ look: "night" });
    v.engine.setCamera([0.2, -0.7, 0.3], [0.4, 0, 0]);
    const next = v.pose();
    v.set({ look: "studio" });
    expect(v.pose()).toEqual(next);
    // A view from the toolbar is a new start.
    v.set({ view: "iso", look: "night" });
    expect(v.pose()).not.toEqual(next);
  });

  it("does not go further off for a short rocket that is mostly lit", () => {
    const v = view();
    v.set({ hidden: ["bay"], view: "side" });
    const before = v.tube();
    v.set({ look: "night" });
    expect(v.tube()).toBeGreaterThan(0.95 * before);
  });

  it("is the studio's own again, whatever has grown over the view meanwhile", () => {
    const v = view();
    v.engine.setOccluders([{ x: 0, y: 0, w: 200, h: 80 }]);
    v.set({ view: "side" });
    v.set({ view: "iso" });
    const studio = v.pose();
    v.engine.setOccluders([]);
    v.set({ look: "night" });
    v.engine.setOccluders([{ x: 0, y: 0, w: 300, h: 260 }]);
    v.set({ look: "studio" });
    expect(v.pose()).toEqual(studio);
    // Another view is framed clear of it as it is now.
    v.set({ view: "side" });
    v.engine.setOccluders([{ x: 0, y: 0, w: 300, h: 260 }]);
    v.set({ view: "iso" });
    expect(v.pose()).not.toEqual(studio);
  });

  it("is left alone for a rocket with nothing lit", () => {
    const v = view(false);
    const studio = v.pose();
    v.set({ look: "night" });
    expect(v.pose()).toEqual(studio);
  });
});
