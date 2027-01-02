/**
 * Where the mesh of a custom part comes from: the CAD worker's, which the
 * sidecar keeps by the hash of the file and the app server hands out. rw-wasm
 * has no kernel and draws no part. Only the fetch is here; `part-shapes.ts`
 * finds the keys for the assembly model, the Parts page has them in its part.
 */
import { decodePartMesh, PART_MESH_PATH, type PartMeshFile } from "@rw/contracts";

export interface KernelMeshDeps {
  /** The bytes at `url`; `null` for 404: the cache has let it go, or the part was built elsewhere. `anew`: not those the browser has kept. */
  fetchMesh: (url: string, anew?: boolean) => Promise<Uint8Array | null>;
  /** BLAKE3 in lower-case hex (rw-wasm `contentHash`). */
  hash: (bytes: Uint8Array) => Promise<string>;
}

/** `<base>/api/projects/<p>/parts/meshes/<key>` */
export function partMeshUrl(baseUrl: string, projectId: string, key: string): string {
  const path = PART_MESH_PATH.replace(":projectId", encodeURIComponent(projectId)).replace(":key", encodeURIComponent(key));
  return `${baseUrl.replace(/\/+$/, "")}${path}`;
}

/**
 * The mesh `key` names, or `null` when it is not at hand. Bytes that are not
 * the ones `key` names are a damaged file: `remake` asks the session for the
 * part, which looks at the file and makes it again, and then it is fetched once
 * more. Throws when that is no better, so a part is never drawn as another.
 */
export async function loadPartMesh(baseUrl: string, projectId: string, key: string, deps: KernelMeshDeps, remake: () => Promise<unknown>): Promise<PartMeshFile | null> {
  const url = partMeshUrl(baseUrl, projectId, key);
  let bytes = await deps.fetchMesh(url);
  if (bytes === null) return null;
  if ((await deps.hash(bytes)) !== key) {
    await remake();
    bytes = await deps.fetchMesh(url, true);
    if (bytes === null) return null;
    const got = await deps.hash(bytes);
    if (got !== key) throw new Error(`part mesh ${key}: the server sent ${got}`);
  }
  return decodePartMesh(bytes);
}

/** Browser defaults: `fetch`, and `@rw/rw-wasm` for the hash. */
export function browserKernelMeshDeps(): KernelMeshDeps {
  return {
    fetchMesh: async (url, anew = false) => {
      const res = await fetch(url, anew ? { cache: "reload" } : {});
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
