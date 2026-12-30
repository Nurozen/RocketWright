/** The meshes the Parts page's tests draw, by key. Apart from the harness: a module mock reads it before the page is loaded. Test data only. */
import type { PartMeshFile } from "@rw/contracts";
import { boxMesh } from "../../viewport/topoFixture.ts";

/** A 40 x 40 x 4 slab whose right side is a round. */
export function slab(height = 4): PartMeshFile {
  const { mesh } = boxMesh([0, 0, 0], [40, 40, height], "Slab");
  return { ...mesh, faces: mesh.faces.map((f) => (f.name === "Slab/x1" ? { ...f, label: 'round of "Rounded edge", radius 1 mm' } : f)) };
}

/** What each mesh key holds: `slab` and `slab8` unless a test adds to it. */
export const meshes = new Map<string, PartMeshFile>([
  ["slab", slab()],
  ["slab8", slab(8)],
]);
export const meshOf = async (_http: string, _project: string, key: string): Promise<PartMeshFile | null> => meshes.get(key) ?? null;
