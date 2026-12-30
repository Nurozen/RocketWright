import { decodePartMesh } from "@rw/contracts";
import { readFileSync } from "node:fs";
import * as THREE from "three/webgpu";
import { describe, expect, it } from "vitest";
import { boxMesh } from "../../viewport/topoFixture.ts";
import { buildPartScene, looksOf, sectionAt, sectionPlane, sectionRange } from "./partScene.ts";
import { DEFAULT_SECTION } from "./partsUi.ts";

const wedge = () => decodePartMesh(new Uint8Array(readFileSync(new URL("../../../../../../crates/rw-part/tests/mesh/wedge.rwmesh", import.meta.url))));
const BOX = new THREE.Box3(new THREE.Vector3(-10, 0, 5), new THREE.Vector3(10, 40, 25));

describe("the section plane", () => {
  it("starts in the middle, and stays inside the part wherever it is put", () => {
    expect(sectionRange(BOX, "y")).toEqual({ min: 0, max: 40 });
    expect(sectionAt(BOX, { axis: "y", at: null })).toBe(20);
    expect(sectionAt(BOX, { axis: "z", at: 7 })).toBe(7);
    expect(sectionAt(BOX, { axis: "z", at: 99 })).toBe(25);
    expect(sectionRange(new THREE.Box3(), "x")).toEqual({ min: 0, max: 0 });
  });

  it("cuts away the half toward the isometric camera, and the other when flipped", () => {
    const kept = (axis: "x" | "y" | "z", flip: boolean, p: [number, number, number]) => sectionPlane(BOX, { ...DEFAULT_SECTION, on: true, axis, flip }).distanceToPoint(new THREE.Vector3(...p)) >= 0;
    // The camera stands at +X, -Y, +Z.
    expect([kept("x", false, [5, 20, 15]), kept("x", false, [-5, 20, 15])]).toEqual([false, true]);
    expect([kept("y", false, [0, 5, 15]), kept("y", false, [0, 35, 15])]).toEqual([false, true]);
    expect([kept("z", false, [0, 20, 20]), kept("z", false, [0, 20, 10])]).toEqual([false, true]);
    expect([kept("y", true, [0, 5, 15]), kept("y", true, [0, 35, 15])]).toEqual([true, false]);
  });
});

describe("the part's scene", () => {
  it("holds each body under its name, with its edges, inside the box the section moves through", () => {
    const mesh = wedge();
    const scene = buildPartScene([{ body: "f4", mesh }]);
    expect(scene.solids.map((s) => s.name)).toEqual(["f4"]);
    const lines = scene.solids[0]!.mesh.children.find((c) => (c as THREE.LineSegments).isLineSegments) as THREE.LineSegments;
    const drawn = mesh.edges.reduce((n, e) => n + (e.points.length / 3 - 1) * 2, 0);
    expect(lines.geometry.getAttribute("position").count).toBe(drawn);
    expect(scene.box.isEmpty()).toBe(false);
    scene.dispose();
  });

  it("moves the clipping plane in the world, and shows the insides and the outline only while it cuts", () => {
    const scene = buildPartScene([{ body: "f4", mesh: wedge() }]);
    const inside = scene.solids[0]!.mesh.children[0]!;
    const outline = scene.decor.children[0]!;
    scene.cut({ ...DEFAULT_SECTION, on: false });
    expect([inside.visible, outline.visible]).toEqual([false, false]);
    scene.cut({ ...DEFAULT_SECTION, on: true, axis: "z", at: scene.box.min.z + 1 });
    expect([inside.visible, outline.visible]).toEqual([true, true]);
    // The part's z is up in the world: what is below the plane stays.
    expect(scene.section.normal.toArray().map((x) => Math.round(x) + 0)).toEqual([0, -1, 0]);
    expect(scene.section.constant).toBeCloseTo(scene.box.min.z + 1);
    scene.dispose();
  });
});

describe("the colors of a part", () => {
  it("are those the document gives bodies and faces, the later one winning", () => {
    const looks = looksOf([{ on: [{ body: "f4" }, { edge: "e" }], color: "#ff0000" }, { on: [{ face: "Slab/z1" }], color: "#0000ff" }, { on: [{ body: "f4" }], roughness: 1 }]);
    expect(looks).toEqual([
      { kind: "body", name: "f4", color: "#ff0000" },
      { kind: "face", name: "Slab/z1", color: "#0000ff" },
    ]);
    const { mesh } = boxMesh([0, 0, 0], [1, 1, 1], "Slab");
    const scene = buildPartScene([{ body: "f4", mesh }], undefined, looks);
    const colors = scene.solids[0]!.mesh.geometry.getAttribute("color");
    const of = (face: string) => {
      const v = mesh.triangles[3 * mesh.faces.find((f) => f.name === face)!.firstTriangle]!;
      return [colors.getX(v), colors.getY(v), colors.getZ(v)];
    };
    expect([of("Slab/x0"), of("Slab/z1")]).toEqual([[1, 0, 0], [0, 0, 1]]);
    scene.dispose();
    const plain = buildPartScene([{ body: "f9", mesh }], undefined, [looks[0]!]);
    expect(plain.solids[0]!.mesh.geometry.getAttribute("color")).toBeUndefined();
    plain.dispose();
  });
});
