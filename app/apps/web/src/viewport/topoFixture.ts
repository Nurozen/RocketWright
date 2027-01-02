/** A block as a mesh file, and a camera to pick it with. Test data only. */
import type { PartMeshFile } from "@rw/contracts";
import * as THREE from "three/webgpu";
import { pickCamera, type PickCamera, type TopoBody } from "./topoPick.ts";

/** An axis-aligned box: faces x0, x1, y0, y1, z0, z1; twelve edges; eight corners. */
export function boxMesh(min: readonly number[], max: readonly number[], id: string): TopoBody {
  const positions: number[] = [];
  const normals: number[] = [];
  const triangles: number[] = [];
  const faces: PartMeshFile["faces"] = [];
  const c = (k: number, hi: boolean) => (hi ? max : min)[k]!;
  for (let axis = 0; axis < 3; axis++) {
    for (const hi of [false, true]) {
      const [u, v] = [(axis + 1) % 3, (axis + 2) % 3];
      const base = positions.length / 3;
      for (const [a, b] of [[false, false], [true, false], [true, true], [false, true]] as const) {
        const p = [0, 0, 0];
        p[axis] = c(axis, hi);
        p[u] = c(u, a);
        p[v] = c(v, b);
        positions.push(...p);
        const n = [0, 0, 0];
        n[axis] = hi ? 1 : -1;
        normals.push(...n);
      }
      faces.push({ firstTriangle: triangles.length / 3, triangleCount: 2, name: `${id}/${"xyz"[axis]}${hi ? 1 : 0}`, label: `flat face of "${id}", facing ${hi ? "+" : "-"}${"XYZ"[axis]}` });
      triangles.push(...(hi ? [0, 1, 2, 0, 2, 3] : [0, 2, 1, 0, 3, 2]).map((i) => base + i));
    }
  }
  const edges: PartMeshFile["edges"] = [];
  for (let axis = 0; axis < 3; axis++)
    for (const a of [false, true])
      for (const b of [false, true]) {
        const at = (t: boolean) => {
          const p = [0, 0, 0];
          p[axis] = c(axis, t);
          p[(axis + 1) % 3] = c((axis + 1) % 3, a);
          p[(axis + 2) % 3] = c((axis + 2) % 3, b);
          return p;
        };
        edges.push({ points: new Float32Array([...at(false), ...at(true)]), name: `${id}/e${"xyz"[axis]}${+a}${+b}` });
      }
  const vertices: PartMeshFile["vertices"] = [];
  for (const x of [false, true]) for (const y of [false, true]) for (const z of [false, true]) vertices.push({ position: [c(0, x), c(1, y), c(2, z)], name: `${id}/v${+x}${+y}${+z}` });
  return { body: id, mesh: { positions: new Float32Array(positions), normals: new Float32Array(normals), triangles: new Uint32Array(triangles), faces, edges, vertices } };
}

/** A camera at `eye` looking at the origin of a 400 x 300 canvas. */
export function cameraAt(eye: readonly [number, number, number], up: readonly [number, number, number] = [0, 0, 1]): PickCamera {
  const camera = new THREE.PerspectiveCamera(30, 400 / 300, 0.1, 1000);
  camera.up.set(...up);
  camera.position.set(...eye);
  camera.lookAt(0, 0, 0);
  camera.updateMatrixWorld();
  return pickCamera(camera, new THREE.Matrix4(), { w: 400, h: 300 });
}
