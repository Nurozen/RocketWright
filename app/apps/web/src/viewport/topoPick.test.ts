/**
 * Picking on made blocks: one, two one behind the other, and one cut open.
 */
import * as THREE from "three/webgpu";
import { describe, expect, it } from "vitest";
import { boxMesh, cameraAt } from "./topoFixture.ts";
import { topoKey } from "./topo.ts";
import { anchorOf, buildTopoIndex, edgeAt, neighbours, pickAt, pickBox, project, topoOf, type Hit } from "./topoPick.ts";

const names = (hits: readonly Hit[]) => hits.map((h) => `${h.topo.name}${h.visible ? "" : "?"}`);
const block = boxMesh([-10, -10, -10], [10, 10, 10], "a");
const front = cameraAt([0, -100, 0]);

describe("pickAt", () => {
  const index = buildTopoIndex([block]);

  it("finds the face under the pointer, then the one behind it", () => {
    const hits = pickAt(index, front, 200, 150);
    expect(names(hits)).toEqual(["a/y0", "a/y1?"]);
    expect(hits[0]!.point.distanceTo(new THREE.Vector3(0, -10, 0))).toBeLessThan(1e-6);
    expect(pickAt(index, front, 2, 2)).toEqual([]);
  });

  it("prefers a corner to an edge and an edge to a face, near them", () => {
    const corner = project(front, new THREE.Vector3(10, -10, 10))!;
    expect(names(pickAt(index, front, corner.x - 1, corner.y + 1)).slice(0, 4)).toEqual(["a/v101", "a/ex01", "a/ez10", "a/y0"]);
    const edge = project(front, new THREE.Vector3(0, -10, 10))!;
    expect(names(pickAt(index, front, edge.x, edge.y + 3)).slice(0, 2)).toEqual(["a/ex01", "a/y0"]);
    // Just off the part the edge is still caught, and the edge behind it is not in sight.
    const off = names(pickAt(index, front, edge.x, edge.y - 2));
    expect(off[0]).toBe("a/ex01");
    expect(names(pickAt(index, front, edge.x, edge.y + 12))[0]).toBe("a/y0");
  });

  it("lists an edge on the far side behind the faces before it", () => {
    const hidden = project(front, new THREE.Vector3(0, 10, 10))!;
    const hits = names(pickAt(index, front, hidden.x, hidden.y));
    expect(hits[0]).toBe("a/y0");
    expect(hits).toContain("a/ex11?");
  });

  it("steps through two bodies nearest first", () => {
    const two = buildTopoIndex([boxMesh([-10, 20, -10], [10, 30, 10], "b"), block]);
    expect(names(pickAt(two, front, 200, 150))).toEqual(["a/y0", "a/y1?", "b/y0?", "b/y1?"]);
    expect(names(pickAt(two, front, 200, 150, { filter: "body" }))).toEqual(["a", "b?"]);
    expect(names(pickAt(two, front, 200, 150, { filter: "edge" }))).toEqual([]);
  });

  it("neither takes what the section cut away nor looks through the cut", () => {
    // Everything before y = 0 is gone.
    const section = new THREE.Plane(new THREE.Vector3(0, 1, 0), 0);
    const hits = pickAt(index, front, 200, 150, { section });
    expect(names(hits)).toEqual(["a/y1?"]);
    const edge = project(front, new THREE.Vector3(0, -10, 10))!;
    expect(names(pickAt(index, front, edge.x, edge.y, { section })).some((n) => n.startsWith("a/ex01"))).toBe(false);
  });

  it("finds where on a receding edge the pointer is", () => {
    const c = cameraAt([60, -60, 40]);
    const want = new THREE.Vector3(10, 4, 10);
    const s = project(c, want)!;
    const hit = pickAt(index, c, s.x, s.y).find((h) => h.topo.name === "a/ey11")!;
    expect(hit.point.distanceTo(want)).toBeLessThan(1e-3);
  });
});

describe("pickBox", () => {
  const index = buildTopoIndex([block]);
  const at = (x: number, y: number, z: number) => project(front, new THREE.Vector3(x, y, z))!;

  it("inside takes what the box holds whole, touch also what it crosses", () => {
    const a = at(-13, -10, 13);
    const b = at(4, -10, -13);
    const box = { x0: a.x, y0: a.y, x1: b.x, y1: b.y };
    const inside = pickBox(index, front, box, "inside").map((t) => t.name);
    expect(inside.toSorted()).toEqual(["a/x0", "a/ey00", "a/ey10", "a/ez00", "a/ez01", "a/v000", "a/v001", "a/v010", "a/v011"].toSorted());
    const touch = pickBox(index, front, box, "touch").map((t) => t.name);
    expect(touch).toEqual(expect.arrayContaining([...inside, "a/y0", "a/y1", "a/z0", "a/z1", "a/ex00", "a/ex01"]));
    expect(touch).not.toContain("a/x1");
    expect(touch).not.toContain("a/v100");
  });

  it("takes a face the box lies within, by touch alone", () => {
    const a = at(-2, -10, 2);
    const b = at(2, -10, -2);
    const box = { x0: b.x, y0: b.y, x1: a.x, y1: a.y };
    expect(pickBox(index, front, box, "inside")).toEqual([]);
    expect(pickBox(index, front, box, "touch").map((t) => t.name)).toEqual(["a/y0", "a/y1"]);
  });

  it("takes whole bodies when bodies are asked for", () => {
    const all = { x0: 0, y0: 0, x1: 400, y1: 300 };
    expect(pickBox(index, front, all, "inside", { filter: "body" }).map(topoKey)).toEqual(["body a a"]);
    const half = { x0: 0, y0: 0, x1: 200, y1: 300 };
    expect(pickBox(index, front, half, "inside", { filter: "body" })).toEqual([]);
    expect(pickBox(index, front, half, "touch", { filter: "body" })).toHaveLength(1);
  });
});

describe("what a mesh file does not say", () => {
  it("finds the faces that meet at an edge and at a corner", () => {
    const n = neighbours(block.mesh);
    const face = (i: number) => block.mesh.faces[i]!.name;
    expect(n.edge(block.mesh.edges.findIndex((e) => e.name === "a/ex01")).map(face).toSorted()).toEqual(["a/y0", "a/z1"]);
    expect(n.vertex(block.mesh.vertices.findIndex((v) => v.name === "a/v101")).map(face).toSorted()).toEqual(["a/x1", "a/y0", "a/z1"]);
  });

  it("puts an anchor on the thing itself", () => {
    const [face] = topoOf(buildTopoIndex([block]), "face");
    const a = anchorOf(block.mesh, face!)!;
    expect(a.point.x).toBe(-10);
    expect(a.normal!.x).toBe(-1);
    expect(anchorOf(block.mesh, { kind: "edge", body: "a", index: 0, name: "" })!.point.toArray()).toEqual([0, -10, -10]);
  });
});

describe("for a field that takes some kinds", () => {
  it("finds only those", () => {
    const index = buildTopoIndex([block]);
    const corner = project(front, new THREE.Vector3(10, -10, 10))!;
    expect(names(pickAt(index, front, corner.x - 1, corner.y + 1, { kinds: ["edge"] })).every((n) => n.startsWith("a/e"))).toBe(true);
    expect(names(pickAt(index, front, 200, 150, { kinds: ["edge", "vertex"] })).filter((n) => !n.endsWith("?"))).toEqual([]);
  });
});

describe("edgeAt", () => {
  it("names the edge a point of the part lies on, and none for a point beside them", () => {
    expect(edgeAt([block], [3, -10, 10])).toBe("a/ex01");
    expect(edgeAt([block], [3, -10.1, 10])).toBe("a/ex01");
    expect(edgeAt([block], [3, -10, 5])).toBeNull();
  });
});
