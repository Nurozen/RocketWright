// @vitest-environment jsdom
/** What the camera does when Night goes on and off. No GPU: the camera and the model are all there is to it. */
import { describe, expect, it } from "vitest";
import { ViewportEngine, type EngineState } from "./engine.ts";
import { glow, plain, rocket } from "./nightFixture.ts";

const base: EngineState = { view: "iso", explode: 0, section: false, showInternals: false, shadows: true, hidden: [], selected: [], look: "studio" };

function view(lit = true) {
  const engine = new ViewportEngine(document.createElement("canvas"));
  engine.setModel(rocket(4, [plain, lit ? glow : plain], "clear_polycarbonate"));
  engine.resize(900, 690);
  let state = base;
  const set = (s: Partial<EngineState>) => engine.setState((state = { ...state, ...s }));
  set({});
  return {
    engine,
    set,
    /** How far the drawn rocket stays from each edge of the view (px). */
    room: () => {
      const all = engine.partFootprints();
      const { w, h } = engine.viewSize();
      return Math.min(...all.flatMap((r) => [r.x, r.y, w - r.x - r.w, h - r.y - r.h]));
    },
    pose: () => [...engine.camera.position.toArray(), ...engine.camera.projectionMatrix.toArray(), ...engine.camera.quaternion.toArray()],
  };
}

describe("the view when Night goes on", () => {
  it.each([[893, 691], [798, 592], [637, 492]])("is the studio's, with all of the rocket in it, at %i by %i", (w, h) => {
    const v = view();
    v.engine.resize(w, h);
    const studio = v.pose();
    expect(v.room()).toBeGreaterThan(8);
    v.set({ look: "night" });
    v.set({ brightness: 0.2, selected: ["tube"] });
    v.set({ hidden: ["strip"] });
    expect(v.pose()).toEqual(studio);
    v.set({ look: "studio", hidden: [], selected: [] });
    expect(v.pose()).toEqual(studio);
  });

  it("holds all of the rocket from any side, and at a size it takes at Night", () => {
    const v = view();
    v.set({ look: "night" });
    for (const of of ["side", "top", "iso"] as const) {
      v.set({ view: of });
      expect(v.room(), of).toBeGreaterThan(8);
    }
    v.engine.resize(637, 492);
    expect(v.room()).toBeGreaterThan(8);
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

  it("does not chase what comes and goes over it", () => {
    const v = view();
    const studio = v.pose();
    v.engine.setOccluders([]);
    v.set({ look: "night" });
    v.engine.setOccluders([{ x: 0, y: 0, w: 300, h: 260 }]);
    v.set({ look: "studio" });
    expect(v.pose()).toEqual(studio);
    // Another view is framed clear of it as it is now.
    v.set({ view: "side" });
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
