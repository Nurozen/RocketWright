import * as THREE from "three/webgpu";
import { describe, expect, it } from "vitest";
import { pickCamera } from "../../../viewport/topoPick.ts";
import { FILE_TO_WORLD } from "../../fabricate/previewScene.ts";
import { plate } from "../fixtures.ts";
import type { PartDoc } from "../model.ts";
import { aroundSketch } from "../PartView.tsx";
import { slab } from "../slabMeshes.ts";
import { frameOf, framePose, sheetOf, toPart, type SketchFrame } from "./frame.ts";
import { Draft, emptySketch, sketchFields } from "./model.ts";

const round = (v: THREE.Vector3) => v.toArray().map((x) => Math.round(x * 1e4) / 1e4 + 0);
const axes = (f: SketchFrame | null) => (f === null ? null : { o: round(f.origin), x: round(f.x), z: round(f.z) });
const planes = (fields: object): PartDoc => plate({ features: [{ id: "f7", name: "Shelf", kind: "plane", status: "ok", fields: fields as never }] });
const at = (on: object, over: object = {}, doc: PartDoc = plate()) => axes(frameOf(sketchFields({ on, ...over }), { doc, bodies: [] }));

describe("where a sketch lies", () => {
  it("is a default plane, moved, turned over and turned about", () => {
    expect(at({ plane: "xz" })).toEqual({ o: [0, 0, 0], x: [1, 0, 0], z: [0, -1, 0] });
    expect(at({ plane: "xy" }, { flip: true })).toEqual({ o: [0, 0, 0], x: [-1, 0, 0], z: [0, 0, -1] });
    expect(at({ plane: "xy" }, { turn: "90 deg" })).toEqual({ o: [0, 0, 0], x: [0, 1, 0], z: [0, 0, 1] });
    expect(at({ plane: "f7" }, {}, planes({ by: "offset", base: { plane: "xy" }, offset: "10 mm" }))).toEqual({ o: [0, 0, 10], x: [1, 0, 0], z: [0, 0, 1] });
  });
  it("is not guessed where only the worker knows it", () => {
    expect(at({ plane: "f7" }, {}, planes({ by: "three_points" }))).toBeNull();
    expect(at({ plane: "xy" }, { turn: "= params.width" })).toBeNull();
    expect(at({ face: "gone" })).toBeNull();
    expect(at({ frame: "f9" })).toBeNull();
  });
  it("is a flat face, with the part's origin dropped on it", () => {
    const bodies = [{ body: "f4", mesh: slab() }];
    const on = (name: string, over: object = {}) => axes(frameOf(sketchFields({ on: { face: name }, ...over }), { doc: plate(), bodies }));
    expect(on("Slab/z1")).toEqual({ o: [0, 0, 4], x: [1, 0, 0], z: [0, 0, 1] });
    // Looking along X, its x is the part's Y.
    expect(on("Slab/x1")).toEqual({ o: [40, 0, 0], x: [0, 1, 0], z: [1, 0, 0] });
    // The middle of a face is the worker's to say.
    expect(on("Slab/z1", { origin: "center" })).toBeNull();
  });
  it("is looked at square, and a place on it comes back from where it is seen", () => {
    const f = frameOf(sketchFields({ on: { plane: "xz" } }), { doc: plate(), bodies: [] })!;
    const pose = framePose(f);
    expect([pose.dir, pose.up]).toEqual([[0, 0, 1], [0, 1, 0]]);
    const camera = new THREE.PerspectiveCamera(24, 4 / 3, 0.1, 1e4);
    camera.position.set(0, 0, 300);
    camera.updateMatrixWorld();
    const sheet = sheetOf(f, pickCamera(camera, FILE_TO_WORLD, { w: 800, h: 600 }));
    const px = sheet.to([10, 20])!;
    expect(px.x).toBeGreaterThan(400);
    expect(px.y).toBeLessThan(300);
    expect(sheet.from(px.x, px.y)).toEqual([expect.closeTo(10), expect.closeTo(20)]);
    expect(sheet.to([1, 0])!.x - sheet.to([0, 0])!.x).toBeCloseTo(sheet.scale, 1);
  });
});

describe("what the view takes in", () => {
  const f = frameOf(emptySketch({ plane: "xy" }), { doc: plate(), bodies: [] })!;
  const drawing = (size: number) => {
    const d = new Draft(emptySketch({ plane: "xy" }));
    d.line(d.point([0, 0]), d.point([size, size]));
    return d.fields;
  };
  const part = new THREE.Box3(new THREE.Vector3(0, 0, 0), new THREE.Vector3(100, 40, 10));
  const wide = (points: readonly (readonly number[])[]) => Math.max(...points.map((p) => p[0]!)) - Math.min(...points.map((p) => p[0]!));
  it("is the part, unless what is drawn is small in it; then that, with room beside it", () => {
    expect(aroundSketch(f, emptySketch({ plane: "xy" }), part)).toBeUndefined();
    expect(wide(aroundSketch(f, drawing(60), part)!)).toBe(100);
    const near = wide(aroundSketch(f, drawing(4), part)!);
    expect(near).toBeGreaterThan(8);
    expect(near).toBeLessThan(40);
  });
  it("is a sheet of a size to draw on, where there is nothing yet", () => {
    expect(wide(aroundSketch(f, emptySketch({ plane: "xy" }), null)!)).toBeGreaterThan(40);
    expect(wide(aroundSketch(f, drawing(60), null)!)).toBeCloseTo(102);
    expect(toPart(f, [1, 2]).toArray()).toEqual([1, 2, 0]);
  });
});
