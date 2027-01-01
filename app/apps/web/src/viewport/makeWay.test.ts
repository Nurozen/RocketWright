// @vitest-environment jsdom
/** What the camera does when the panel of a placement grows over the view. No GPU: the camera and the model are all there is to it. */
import { describe, expect, it } from "vitest";
import { ViewportEngine, type EngineState } from "./engine.ts";
import { rectsTouch } from "./fit.ts";
import { rocket } from "./nightFixture.ts";

const [W, H] = [637, 486];
const panel = (h: number) => ({ x: 325, y: 0, w: 312, h });
const bar = { x: 20, y: H - 62, w: 590, h: 62 };
const placing: EngineState = { view: "side", explode: 0, section: true, showInternals: false, shadows: true, hidden: [], selected: [], look: "studio", focus: ["strip", "tube"] };

function view() {
  const engine = new ViewportEngine(document.createElement("canvas"));
  engine.setModel(rocket());
  engine.resize(W, H, 312);
  engine.setOccluders([panel(260), bar]);
  engine.setState(placing);
  return {
    engine,
    pose: () => [...engine.camera.position.toArray(), ...engine.camera.projectionMatrix.toArray()],
    /** Whether anything of the rocket is under the panel. */
    covered: (h: number) => engine.partFootprints(24).some((r) => rectsTouch(r, panel(h), 0)),
    /** Where the rocket's upper wall is, and the lower one. */
    top: () => Math.min(...engine.partFootprints(24).map((r) => r.y)),
    foot: () => Math.max(...engine.partFootprints(24).map((r) => r.y + r.h)),
  };
}

describe("the view when the panel over it grows", () => {
  it("is framed again where the panel came over the rocket, clear of it and of the bar at the foot", () => {
    const v = view();
    const h = Math.ceil(v.top()) + 12;
    expect([v.covered(260), v.covered(h)]).toEqual([false, true]);
    v.engine.makeWay([panel(h), bar]);
    expect(v.covered(h)).toBe(false);
    expect(v.foot()).toBeLessThanOrEqual(bar.y);
  });

  it("stays where it is while the panel leaves the rocket alone, and when it is small again", () => {
    const v = view();
    const first = v.pose();
    v.engine.makeWay([panel(Math.floor(v.top()) - 4), bar]);
    expect(v.pose()).toEqual(first);
    v.engine.makeWay([panel(Math.ceil(v.top()) + 12), bar]);
    const second = v.pose();
    expect(second).not.toEqual(first);
    v.engine.makeWay([panel(200), bar]);
    expect(v.pose()).toEqual(second);
  });

  it("is the person's own where they have moved it", () => {
    const v = view();
    v.engine.setCamera([0.35, -1, 0], [0.35, 0, 0]);
    const mine = v.pose();
    v.engine.makeWay([panel(H - 80), bar]);
    expect(v.pose()).toEqual(mine);
  });
});
