/** The picture of a part on a face, held to where the model itself puts one on a frame that is the same. */
import type { EvaluatedModel, schema } from "@rw/contracts";
import * as THREE from "three/webgpu";
import { beforeAll, describe, expect, it } from "vitest";
import { framesOf } from "../../viewport/mates.ts";
import type { EvalComponent } from "../../viewport/part-shapes.ts";
import { copyMatrices } from "../../viewport/placed-parts.ts";
import { placedOnFace, waitingMounts } from "./facePlace.ts";
import { placementOps, readPlacement, type Component, type Placement } from "./placement.ts";
import { litCore, litFiles } from "./placementFixture.ts";

let core: Awaited<ReturnType<typeof litCore>>;
const files = litFiles();
let saved: EvaluatedModel;
beforeAll(async () => {
  core = await litCore();
  saved = core.applyAndEval({ files, ops: [] });
});

const find = (m: EvaluatedModel, id: string) => m.components.find((c) => c.id === id)! as EvalComponent;
const where = (m: EvaluatedModel, id: string) => {
  const c = find(m, id);
  const part = c.shape as schema.PlacedPart;
  return copyMatrices(c, part, part.solid!).flatMap((x) => x.elements.map((v) => Math.round(v * 1e6) / 1e6 + 0));
};
const put = (id: string, p: Placement) => core.applyAndEval({ files, ops: placementOps(files, saved.components as Component[], find(saved, id) as Component, p) });

describe("a part on a face that is not measured yet", () => {
  it("is drawn where the model puts it once it is, with what is mounted on it", () => {
    const start = readPlacement(files, find(saved, "carrier") as Component)!;
    for (const change of [{}, { x: "12 mm", y: "3 mm", z: "-2 mm" }, { turn: "30 deg", flip: true }, { spin: "25 deg", x: "5 mm" }, { frame: "f45", turn: "90 deg" }] satisfies Partial<Placement>[]) {
      const on = { component: "airframe", frame: "bore" };
      const p = { ...start, on, ...change };
      const frame = framesOf(find(saved, "airframe")).find((f) => f.frame === "bore")!.at;
      const want = put("carrier", p);
      const waits = put("carrier", { ...p, on: { ...on, face: "round face" } });
      expect(waitingMounts(waits).sort()).toEqual(["carrier", "light_strip"]);
      const got = placedOnFace(waits, saved, "carrier", { ...p, on: { ...on, face: "round face" } }, frame);
      for (const id of ["carrier", "light_strip"]) expect(where(got, id), `${id} ${JSON.stringify(change)}`).toEqual(where(want, id));
      expect(find(got, "carrier").x_fore).toBeCloseTo(find(want, "carrier").x_fore, 9);
    }
  });

  it("is left where it is while a size of it is an expression, and the others stand where the session says", () => {
    const start = readPlacement(files, find(saved, "carrier") as Component)!;
    const p = { ...start, on: { component: "nose", frame: "aft bore", face: "" }, x: "= payload_tube.length / 10" };
    const waits = put("carrier", p);
    expect(placedOnFace(waits, saved, "carrier", p, new THREE.Matrix4())).toBe(waits);
    const got = placedOnFace(waits, saved, "carrier", { ...p, x: "" }, new THREE.Matrix4(), { "dims.components.sled.x_fore": [0.5, 0.6] });
    expect(find(got, "sled").x_fore).toBe(0.6);
  });
});
