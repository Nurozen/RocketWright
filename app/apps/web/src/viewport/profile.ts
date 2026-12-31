/** The side view of a rocket as an outline: how far it reaches up and down at each place along it, put together, from the parts' own triangles. */
import * as THREE from "three/webgpu";
import type { AssemblyModel } from "./scene.ts";

export interface Profile {
  /** Where the outline starts and ends (m from the nose tip, aft positive). */
  from: number;
  to: number;
  /** Highest and lowest point in each of `STEPS` slices of its length; NaN where there is nothing. */
  top: Float32Array;
  bottom: Float32Array;
}

const STEPS = 200;

/** The outline of `ids` together (every part without them), as the rocket is put together whatever is hidden or pulled apart. */
export function profileOf(model: AssemblyModel, ids?: readonly string[]): Profile | null {
  const parts = [...model.parts.values()].filter((p) => ids === undefined || ids.includes(p.id));
  const corners: Float64Array[] = [];
  let [from, to] = [Infinity, -Infinity];
  for (const p of parts) {
    p.node.updateWorldMatrix(true, true);
    // World (x, y, z) is body (x, z, -y).
    const { x: ox, z: oy } = p.node.position;
    for (const mesh of p.meshes) {
      const g = mesh.geometry as THREE.BufferGeometry;
      const pos = g.getAttribute("position");
      const n = g.index?.count ?? pos.count;
      const out = new Float64Array(2 * n);
      const v = new THREE.Vector3();
      for (let i = 0; i < n; i++) {
        v.fromBufferAttribute(pos, g.index ? g.index.getX(i) : i).applyMatrix4(mesh.matrixWorld);
        out[2 * i] = v.x - ox;
        out[2 * i + 1] = v.y - oy;
        from = Math.min(from, v.x - ox);
        to = Math.max(to, v.x - ox);
      }
      corners.push(out);
    }
  }
  if (!(to > from)) return null;
  const top = new Float32Array(STEPS).fill(NaN);
  const bottom = new Float32Array(STEPS).fill(NaN);
  const step = (to - from) / STEPS;
  const mark = (k: number, y: number) => {
    top[k] = Number.isNaN(top[k]!) ? y : Math.max(top[k]!, y);
    bottom[k] = Number.isNaN(bottom[k]!) ? y : Math.min(bottom[k]!, y);
  };
  const slice = (x: number) => Math.min(STEPS - 1, Math.max(0, Math.floor((x - from) / step)));
  for (const c of corners)
    for (let i = 0; i + 5 < c.length; i += 6)
      for (const [a, b] of [[0, 2], [2, 4], [4, 0]] as const) {
        const [x0, y0, x1, y1] = [c[i + a]!, c[i + a + 1]!, c[i + b]!, c[i + b + 1]!];
        mark(slice(x0), y0);
        // A tube has corners at its ends only: its sides are the edges between them.
        const [k0, k1] = [slice(Math.min(x0, x1)), slice(Math.max(x0, x1))];
        for (let k = k0 + 1; k < k1; k++) mark(k, y0 + ((y1 - y0) * (from + (k + 0.5) * step - x0)) / (x1 - x0));
      }
  return { from, to, top, bottom };
}

/** The outline as an SVG path, `x` and `y` turning metres into the picture's own units. */
export function profilePath(p: Profile, x: (m: number) => number, y: (m: number) => number): string {
  const step = (p.to - p.from) / p.top.length;
  const there = [...p.top.keys()].filter((k) => !Number.isNaN(p.top[k]!));
  // To the very ends: a slice stands for its middle.
  const at = (k: number, i: number) => x(p.from + (i === 0 ? k : i === there.length - 1 ? k + 1 : k + 0.5) * step).toFixed(1);
  const up = there.map((k, i) => `${at(k, i)} ${y(p.top[k]!).toFixed(1)}`);
  const down = there.map((k, i) => `${at(k, i)} ${y(p.bottom[k]!).toFixed(1)}`).reverse();
  return `M${[...up, ...down].join("L")}Z`;
}
