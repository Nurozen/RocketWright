import * as THREE from "three/webgpu";
import { describe, expect, it } from "vitest";
import { pickCamera } from "../../../viewport/topoPick.ts";
import { FILE_TO_WORLD } from "../../fabricate/previewScene.ts";
import { allInView, aroundSketch } from "../PartView.tsx";
import { slab } from "../slabMeshes.ts";
import { axesOf, framePose, isFlat, SHEET, sheetOf, toPart } from "./frame.ts";
import { Draft, emptySketch } from "./model.ts";

const XZ = { origin_mm: [0, 0, 7], x: [1, 0, 0], y: [0, 0, 1], normal: [0, -1, 0] } as const;

describe("where a sketch lies", () => {
  it("is where the session says", () => {
    const f = axesOf(XZ);
    expect([f.origin, f.x, f.y, f.z].map((v) => v.toArray())).toEqual([XZ.origin_mm, XZ.x, XZ.y, XZ.normal]);
    expect(toPart(f, [2, 3]).toArray()).toEqual([2, 0, 10]);
  });
  it("can be a face that is flat", () => {
    const bodies = [{ mesh: slab() }];
    expect([isFlat(bodies, "Slab/z1"), isFlat(bodies, "gone"), isFlat([], "Slab/z1")]).toEqual([true, false, false]);
  });
  it("is looked at square, and a place on it comes back from where it is seen", () => {
    const f = axesOf({ ...XZ, origin_mm: [0, 0, 0] });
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

describe("a part that grows", () => {
  it("is known to be past the edge of the canvas", () => {
    const camera = new THREE.PerspectiveCamera(24, 4 / 3, 0.1, 1e4);
    camera.position.set(0, 0, 300);
    camera.updateMatrixWorld();
    const seen = pickCamera(camera, FILE_TO_WORLD, { w: 800, h: 600 });
    const mesh = slab();
    const longer = { ...mesh, positions: mesh.positions.map((v, i) => (i % 3 === 0 ? v * 40 : v)) };
    expect([allInView([{ body: "b", mesh }], seen), allInView([{ body: "b", mesh: longer }], seen), allInView([], seen)]).toEqual([true, false, true]);
  });
});

describe("what the view takes in", () => {
  const f = SHEET;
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
