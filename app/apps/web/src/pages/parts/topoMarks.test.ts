import type { PartMeshFile } from "@rw/contracts";
import * as THREE from "three/webgpu";
import { describe, expect, it } from "vitest";
import type { Topo } from "../../viewport/topo.ts";
import { slab } from "./slabMeshes.ts";
import { buildTopoMarks } from "./topoMarks.ts";

/** A quarter round along x, of radius 1, in four strips: one face, whose corners turn from up to outward. */
function round(): PartMeshFile {
  const [positions, normals, triangles]: [number[], number[], number[]] = [[], [], []];
  for (let i = 0; i <= 4; i++)
    for (const x of [0, 10]) {
      const a = (i * Math.PI) / 8;
      positions.push(x, -Math.sin(a), Math.cos(a));
      normals.push(0, -Math.sin(a), Math.cos(a));
      if (i < 4 && x === 0) triangles.push(2 * i, 2 * i + 1, 2 * i + 2, 2 * i + 1, 2 * i + 3, 2 * i + 2);
    }
  return {
    positions: new Float32Array(positions),
    normals: new Float32Array(normals),
    triangles: new Uint32Array(triangles),
    faces: [{ name: "round", firstTriangle: 0, triangleCount: 8 }],
    edges: [],
    vertices: [],
  } as unknown as PartMeshFile;
}
const FACE: Topo = { kind: "face", body: "b", index: 0, name: "round" };
const faceOf = (group: THREE.Group): THREE.Mesh => group.children[0] as THREE.Mesh;

describe("the colour over the part", () => {
  it("shades what a feature would make by its own normals, so that a narrow round is no flat stripe", () => {
    const marks = buildTopoMarks([{ body: "b", mesh: round() }]);
    for (const role of ["would", "made"] as const) {
      marks.set(role, [FACE]);
      const face = faceOf(marks.group);
      const turns = face.geometry.getAttribute("normal");
      expect(turns.count).toBe(24);
      const up = Array.from({ length: turns.count }, (_, i) => turns.getZ(i));
      expect([Math.min(...up), Math.max(...up)].map((z) => Number(z.toFixed(3)))).toEqual([0, 1]);
      expect((face.material as THREE.MeshBasicNodeMaterial).colorNode, role).not.toBeNull();
      marks.set(role, []);
    }
    marks.dispose();
  });

  it("shades the curved faces alone: a flat one has the plain colour whichever way it is turned", () => {
    const bent = (mesh: PartMeshFile): number[] => {
      const marks = buildTopoMarks([{ body: "b", mesh }]);
      marks.set("made", mesh.faces.map((f, index): Topo => ({ kind: "face", body: "b", index, name: f.name })));
      const of = faceOf(marks.group).geometry.getAttribute("bent");
      const all = Array.from({ length: of.count }, (_, i) => of.getX(i));
      marks.dispose();
      return [...new Set(all)];
    };
    expect([bent(round()), bent(slab())]).toEqual([[1], [0]]);
  });

  it("is one flat colour over what is only picked or pointed at", () => {
    const marks = buildTopoMarks([{ body: "b", mesh: round() }]);
    for (const role of ["pick", "hover", "agent"] as const) {
      marks.set(role, [FACE]);
      expect((faceOf(marks.group).material as THREE.MeshBasicNodeMaterial).colorNode, role).toBeNull();
      marks.set(role, []);
    }
    expect(marks.group.children).toEqual([]);
    marks.dispose();
  });
});
