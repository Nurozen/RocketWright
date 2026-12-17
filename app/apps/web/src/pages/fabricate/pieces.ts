/**
 * Which pieces of a loose solid rest on the print bed, for Fabricate's
 * warning (`s-fab-warning`): the engine says how many separate pieces a solid is
 * (`ExportOut.solids[].parts`) and stands the solid as a whole on the bed,
 * so a piece not under the rest would print in mid-air. Which ones those are
 * is read from the preview mesh the sidecar sent for that solid: its
 * triangles' connected pieces, and the lowest point of each. Nothing here is
 * shown as a number; it only decides between "all on the bed" and "N hang".
 */
import { decodePreviewSolid, type ExportPreviewSolid } from "@rw/contracts";

/** A piece whose lowest point is more than this above the bed (mm) does not rest on it. */
export const RESTS_WITHIN_MM = 0.1;

/**
 * The connected pieces of a preview mesh (triangles sharing a vertex) and
 * how many of them stand clear of the bed (z = 0), or null when the mesh
 * cannot be read.
 */
export function meshPieces(solid: ExportPreviewSolid, restsWithinMm = RESTS_WITHIN_MM): { pieces: number; hanging: number } | null {
  let mesh: { positions: Float32Array; indices: Uint32Array };
  try {
    mesh = decodePreviewSolid(solid);
  } catch {
    return null;
  }
  const n = mesh.positions.length / 3;
  if (n === 0) return null;
  const parent = new Uint32Array(n);
  for (let i = 0; i < n; i++) parent[i] = i;
  const find = (i: number): number => {
    let r = i;
    while (parent[r] !== r) r = parent[r]!;
    while (parent[i] !== r) {
      const next = parent[i]!;
      parent[i] = r;
      i = next;
    }
    return r;
  };
  const join = (a: number, b: number): void => {
    const ra = find(a);
    const rb = find(b);
    if (ra !== rb) parent[ra] = rb;
  };
  const used = new Uint8Array(n);
  const idx = mesh.indices;
  for (let t = 0; t + 2 < idx.length; t += 3) {
    const a = idx[t]!;
    const b = idx[t + 1]!;
    const c = idx[t + 2]!;
    used[a] = used[b] = used[c] = 1;
    join(a, b);
    join(b, c);
  }
  const lowest = new Map<number, number>();
  for (let i = 0; i < n; i++) {
    if (used[i] === 0) continue;
    const r = find(i);
    const z = mesh.positions[i * 3 + 2]!;
    const was = lowest.get(r);
    if (was === undefined || z < was) lowest.set(r, z);
  }
  if (lowest.size === 0) return null;
  const floor = Math.min(...lowest.values());
  let hanging = 0;
  for (const z of lowest.values()) if (z - floor > restsWithinMm) hanging++;
  return { pieces: lowest.size, hanging };
}

/**
 * How many pieces of the loose solids hang above the bed, from the preview's
 * meshes; null when it cannot be told: a solid missing from the preview, or
 * a mesh whose pieces do not match the engine's count (then the mesh is not
 * the whole answer, and the caption says only what the engine says).
 */
export function hangingPieces(loose: readonly { name: string; parts: number }[], solids: readonly ExportPreviewSolid[] | null | undefined): number | null {
  if (loose.length === 0 || solids == null) return null;
  let hanging = 0;
  for (const l of loose) {
    const s = solids.find((x) => x.name === l.name);
    const read = s === undefined ? null : meshPieces(s);
    if (read === null || read.pieces !== l.parts) return null;
    hanging += read.hanging;
  }
  return hanging;
}
