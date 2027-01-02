import * as THREE from "three/webgpu";
import { describe, expect, it } from "vitest";
import type { Topo } from "../../viewport/topo.ts";
import { slab } from "./slabMeshes.ts";
import { edgesTurnedAway } from "./turnedAway.ts";

const mesh = slab();
const bodies = [{ body: "f4", mesh }];
const face = (name: string): Topo => ({ kind: "face", body: "f4", index: mesh.faces.findIndex((f) => f.name === name), name });
const eye = new THREE.Vector3(200, -200, 160);

describe("the edges of what is turned from the eye", () => {
  it("are those round a face seen from behind, and none of one that is seen", () => {
    const back = edgesTurnedAway(bodies, [face("Slab/z0")], { eye });
    expect(back.length).toBeGreaterThan(2);
    for (const e of back) {
      const p = mesh.edges[e.index]!.points;
      expect([p[2], p.at(-1)], e.name).toEqual([0, 0]);
    }
    expect(edgesTurnedAway(bodies, [face("Slab/z1")], { eye })).toEqual([]);
    // From below it is the other way round, and without perspective only the way counts.
    expect(edgesTurnedAway(bodies, [face("Slab/z0")], { eye: new THREE.Vector3(0, 0, -200) })).toEqual([]);
    expect(edgesTurnedAway(bodies, [face("Slab/z1")], { eye, way: new THREE.Vector3(0, 0, 1) }).length).toBeGreaterThan(2);
  });
});
