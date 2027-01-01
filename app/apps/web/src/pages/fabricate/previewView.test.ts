// @vitest-environment jsdom
/** What the view shows, by its camera alone: nothing is drawn here. */
import * as THREE from "three/webgpu";
import { describe, expect, it } from "vitest";
import { buildPartScene } from "../parts/partScene.ts";
import { slab } from "../parts/slabMeshes.ts";
import { buildTopoIndex, pickAt, project } from "../../viewport/topoPick.ts";
import { PreviewView, type PreviewLook } from "./previewView.ts";

const BODIES = [{ body: "f4", mesh: slab() }];
const TOP: PreviewLook = { view: "iso", bed: false, shadows: false, section: false, dimensions: false, pose: { dir: [0, 1, 0], up: [0, 0, -1] } };

function open(look: PreviewLook): PreviewView {
  const view = new PreviewView(document.createElement("canvas"), { x0: 0.1, y0: 0.1, x1: 0.9, y1: 0.8 });
  view.resize(800, 600);
  view.setLook(look);
  view.setScene(buildPartScene(BODIES, BODIES), "print");
  return view;
}
const at = (view: PreviewView, p: [number, number, number]) => project(view.pickCamera(), p)!;
const box = (() => {
  const b = new THREE.Box3().setFromArray(slab().positions as unknown as number[]);
  return { min: b.min.toArray(), max: b.max.toArray() };
})();

describe("the view of a part without perspective", () => {
  it("has what is above or below a place where that place is, and the part where it fits", () => {
    const view = open({ ...TOP, flat: true });
    for (const [x, y] of [[box.min[0], box.min[1]], [box.max[0], box.max[1]], [box.max[0], box.min[1]]] as const) {
      const [low, high] = [at(view, [x, y, box.min[2] - 20]), at(view, [x, y, box.max[2] + 20])];
      expect(Math.hypot(low.x - high.x, low.y - high.y)).toBeLessThan(1e-6);
    }
    const [a, b] = [at(view, [box.min[0], box.max[1], 0]), at(view, [box.max[0], box.min[1], 0])];
    // One way it goes from side to side of its place, and the other way it is in the middle of it.
    expect(Math.min(Math.abs(a.x - 80) + Math.abs(b.x - 720), Math.abs(a.y - 60) + Math.abs(b.y - 480))).toBeLessThan(1e-3);
    expect((a.x + b.x) / 2).toBeCloseTo(400);
    expect((a.y + b.y) / 2).toBeCloseTo(270);
  });
  it("is that only for as long as it is asked for: the camera goes back to what it was", () => {
    const view = open(TOP);
    const places: [number, number, number][] = [[box.max[0], box.max[1], box.max[2]], [box.min[0], box.min[1], box.min[2]]];
    const was = places.map((p) => at(view, p));
    expect(Math.hypot(at(view, [box.max[0], box.max[1], 20]).x - was[0]!.x)).toBeGreaterThan(1);
    view.setLook({ ...TOP, flat: true });
    expect(at(view, places[0]!)).not.toEqual(was[0]);
    view.setLook(TOP);
    places.forEach((p, i) => {
      expect(at(view, p).x).toBeCloseTo(was[i]!.x);
      expect(at(view, p).y).toBeCloseTo(was[i]!.y);
    });
  });
  it("is pointed at straight down: the top is hit before what is under it, out to its edge", () => {
    const view = open({ ...TOP, flat: true });
    const index = buildTopoIndex(BODIES);
    const inset = 0.5;
    const p = at(view, [box.max[0] - inset, box.max[1] - inset, 0]);
    const faces = pickAt(index, view.pickCamera(), p.x, p.y, { kinds: ["face"] });
    expect(faces.map((h) => h.topo.name)).toEqual(["Slab/z1", "Slab/z0"]);
    expect(faces.map((h) => h.visible)).toEqual([true, false]);
    expect(faces[0]!.point.x).toBeCloseTo(box.max[0] - inset);
    expect(faces[1]!.point.x).toBeCloseTo(box.max[0] - inset);
    const corner = at(view, box.max as [number, number, number]);
    const [vertex] = pickAt(index, view.pickCamera(), corner.x, corner.y, { kinds: ["vertex"] });
    expect(vertex).toMatchObject({ visible: true });
    expect(vertex!.point.toArray()).toEqual(box.max);
  });
});
