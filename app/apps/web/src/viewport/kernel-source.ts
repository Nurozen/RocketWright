/**
 * Where the mesh of a custom part comes from: the CAD worker's, which the
 * sidecar keeps by the hash of the file and the app server hands out. rw-wasm
 * has no kernel and draws no part. Only the fetch is here; `part-shapes.ts`
 * finds the keys for the assembly model, the Parts page has them in its part.
 */
import { decodePartMesh, PART_MESH_PATH, type PartMeshFile } from "@rw/contracts";

export interface KernelMeshDeps {
  /** The bytes at `url`; `null` for 404: the cache has let it go, or the part was built elsewhere. */
  fetchMesh: (url: string) => Promise<Uint8Array | null>;
  /** BLAKE3 in lower-case hex (rw-wasm `contentHash`). */
  hash: (bytes: Uint8Array) => Promise<string>;
}

/** `<base>/api/projects/<p>/parts/meshes/<key>` */
export function partMeshUrl(baseUrl: string, projectId: string, key: string): string {
  const path = PART_MESH_PATH.replace(":projectId", encodeURIComponent(projectId)).replace(":key", encodeURIComponent(key));
  return `${baseUrl.replace(/\/+$/, "")}${path}`;
}

/**
 * The mesh `key` names, or `null` when it is not at hand. Throws for bytes
 * that are not the ones `key` names, so a part is never drawn as another.
 */
export async function loadPartMesh(baseUrl: string, projectId: string, key: string, deps: KernelMeshDeps): Promise<PartMeshFile | null> {
  const bytes = await deps.fetchMesh(partMeshUrl(baseUrl, projectId, key));
  if (bytes === null) return null;
  const got = await deps.hash(bytes);
  if (got !== key) throw new Error(`part mesh ${key}: the server sent ${got}`);
  return decodePartMesh(bytes);
}

/** Browser defaults: `fetch`, and `@rw/rw-wasm` for the hash. */
export function browserKernelMeshDeps(): KernelMeshDeps {
  return {
    fetchMesh: async (url) => {
      const res = await fetch(url);
      if (res.status === 404) return null;
      if (!res.ok) throw new Error(`part mesh: HTTP ${res.status}`);
      return new Uint8Array(await res.arrayBuffer());
    },
    hash: async (bytes) => {
      const { loadRwWasm } = await import("@rw/rw-wasm");
      return (await loadRwWasm()).contentHash(bytes);
    },
  };
}
