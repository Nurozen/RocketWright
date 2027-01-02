/** What a part can be placed on: each frame lies where the model's own rule puts a part mounted there, and the pointer finds what it is on. */
import type { EvaluatedModel, PatchOp, schema } from "@rw/contracts";
import * as THREE from "three/webgpu";
import { beforeAll, describe, expect, it } from "vitest";
import { litCore, litFiles } from "../pages/assembly/placementFixture.ts";
import { frameOfSurface, framesOf, mateUnder, type MateSight } from "./mates.ts";
import type { EvalComponent } from "./part-shapes.ts";

let core: Awaited<ReturnType<typeof litCore>>;
let model: EvaluatedModel;
const files = litFiles();
const of = (id: string) => model.components.find((c) => c.id === id)! as EvalComponent;
const v = (x: number, y: number, z: number) => new THREE.Vector3(x, y, z);

beforeAll(async () => {
  core = await litCore();
  model = core.applyAndEval({ files, ops: [] });
});

/** Where the model puts the `led` part by its fore end on `on`. */
function mounted(on: string): schema.PartPose {
  const ops: PatchOp[] = [{ op: "add", path: "/c/probe", value: { type: "part", document: "led", attach: { to: "payload_tube.mid" }, mount: { frame: "fore", on } } as never }];
  const c = core.applyAndEval({ files, ops }).components.find((o) => o.id === "probe")!;
  const mount = (c.shape as schema.PlacedPart).mount!;
  expect(mount.status, on).toBe("current");
  return mount.pose!;
}

describe("the frames of a component", () => {
  it("are where the model puts a part that is mounted on them", () => {
    // A turned and set-off component as well: the rail button stands on the outside of its tube at 45 degrees.
    for (const id of ["nose", "payload_tube", "payload_coupler", "bay_bulkhead", "mount", "ring_aft", "fins", "button_fore", "carrier"]) {
      const frames = framesOf(of(id));
      expect(frames.map((f) => f.frame)).toEqual(expect.arrayContaining(["fore", "mid", "aft", "axis"]));
      for (const f of frames) {
        const { at, turn } = mounted(`${id}.${f.frame}`);
        const e = f.at.elements;
        // The led's own fore end is its origin, so its pose is the frame.
        for (const i of [0, 1, 2]) {
          expect(e[12 + i], `${id}.${f.frame} at ${i}`).toBeCloseTo(at[i]!, 9);
          for (const k of [0, 1, 2]) expect(e[4 * k + i], `${id}.${f.frame} turn ${i}${k}`).toBeCloseTo(turn[i]![k]!, 9);
        }
      }
    }
    expect(framesOf(of("payload_tube")).map((f) => f.frame)).toEqual(["fore", "mid", "aft", "axis", "bore", "outer"]);
    expect(framesOf(of("carrier")).map((f) => f.frame)).toEqual(["fore", "mid", "aft", "axis", "f45"]);
  });

  it("has none for a part that is not built", () => {
    const c = of("carrier");
    expect(framesOf({ ...c, shape: { ...c.shape, solid: null } } as never)).toEqual([]);
  });
});

describe("a surface that is clicked", () => {
  it("is the end it is at, the bore or the outside of what is round, and the nearest frame of a custom part", () => {
    const tube = of("payload_tube");
    expect(frameOfSurface(tube, v(0.2, 0.032, 0), v(-1, 0, 0))).toBe("fore");
    expect(frameOfSurface(tube, v(0.5, 0.032, 0), v(1, 0, 0))).toBe("aft");
    expect(frameOfSurface(tube, v(0.3, 0, 0.033), v(0, 0, 1))).toBe("outer");
    expect(frameOfSurface(tube, v(0.3, 0, -0.0315), v(0, 0, 1))).toBe("bore");
    // A nose cone has no wall of one size.
    expect(frameOfSurface(of("nose"), v(0.1, 0, 0.02), v(-0.2, 0, 0.98))).toBe("axis");
    expect(frameOfSurface(of("carrier"), v(0.35, 0.002, 0.018), v(0, 0, 1))).toBe("f45");
    expect(frameOfSurface(of("carrier"), v(0.22, 0.018, 0), v(0, 1, 0))).toBe("fore");
  });
});

describe("what is under the pointer", () => {
  /** Seen from the side, a pixel a millimetre, x to the right and z up; `at` is the surface a ray meets. */
  const sight = (at: { id: string; point: THREE.Vector3; normal: THREE.Vector3 } | null): MateSight => ({
    surfaceAt: (_x, _y, skip) => (at === null || skip.has(at.id) ? null : { ...at, distance: 1 + at.point.y }),
    see: (_id, p) => ({ x: p.x * 1000, y: -p.z * 1000, distance: 1 + p.y }),
  });
  const bore = (x: number, z: number) => ({ id: "payload_tube", point: v(x, 0.03, z), normal: v(0, -1, 0) });
  const none: ReadonlySet<string> = new Set();

  it("is a frame whose origin is near, before the wall behind it", () => {
    expect(mateUnder(sight(bore(0.348, 0.003)), 348, -3, model.components, none)).toEqual({ component: "payload_tube", frame: "mid" });
    // The strip seat of the carrier, 18 mm up.
    expect(mateUnder(sight({ id: "carrier", point: v(0.35, 0.002, 0.017), normal: v(0, 0, 1) }), 352, -17, model.components, none)).toEqual({ component: "carrier", frame: "f45" });
  });

  it("is what the pointer is on where two end in one place", () => {
    expect(mateUnder(sight({ id: "electronics_bay", point: v(0.502, 0.03, 0), normal: v(0, -1, 0) }), 502, 0, model.components, new Set(["payload_coupler"]))).toEqual({ component: "electronics_bay", frame: "fore" });
  });

  it("is the axis along the centre line, and the wall away from it", () => {
    expect(mateUnder(sight(bore(0.26, 0.002)), 260, -2, model.components, none)).toEqual({ component: "payload_tube", frame: "axis" });
    expect(mateUnder(sight(bore(0.26, 0.02)), 260, -20, model.components, none)).toEqual({ component: "payload_tube", frame: "bore" });
  });

  it("is not a frame that is hidden behind what is under the pointer", () => {
    const outside = { id: "payload_tube", point: v(0.348, -0.033, 0), normal: v(0, -1, 0) };
    expect(mateUnder(sight(outside), 348, 0, model.components, none)).toEqual({ component: "payload_tube", frame: "outer" });
  });

  it("goes through the part that is being placed, and is nothing where there is nothing", () => {
    expect(mateUnder(sight({ id: "carrier", point: v(0.26, 0, 0.018), normal: v(0, 0, 1) }), 260, -18, model.components, new Set(["carrier"]))).toBeNull();
    expect(mateUnder(sight(null), 2000, 2000, model.components, none)).toBeNull();
  });
});
