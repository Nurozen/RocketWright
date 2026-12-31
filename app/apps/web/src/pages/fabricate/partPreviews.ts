/** The 3D preview of a custom part (`previewFetch.ts` asks): the Session's own `export.preview` takes components only. */
import { encodePreviewSolid, type ExportPreview, type ExportPreviewSolid, type PartMeshFile, type RpcParams } from "@rw/contracts";
import type { RpcLike } from "../../state/rpc.ts";
import { loadPartMesh, type KernelMeshDeps } from "../../viewport/kernel-source.ts";

/** Several bodies as one solid of the preview. */
function joined(name: string, meshes: readonly PartMeshFile[]): ExportPreviewSolid {
  const positions = new Float32Array(meshes.reduce((n, m) => n + m.positions.length, 0));
  const indices = new Uint32Array(meshes.reduce((n, m) => n + m.triangles.length, 0));
  let at = 0;
  let tri = 0;
  for (const m of meshes) {
    positions.set(m.positions, at);
    indices.set(m.triangles.map((i) => i + at / 3), tri);
    at += m.positions.length;
    tri += m.triangles.length;
  }
  return encodePreviewSolid(name, positions, indices);
}

/**
 * The connection with one answer added: `export.preview` of a custom part,
 * drawn from the meshes the CAD worker made of it, as the Parts page draws
 * it. The names are the export's: a STEP file holds the part as one solid,
 * the others one solid for each body.
 */
export function withPartPreviews(client: RpcLike, httpBase: string, deps: KernelMeshDeps): RpcLike {
  const preview = async (projectId: string, part: string, format: string): Promise<ExportPreview> => {
    const { meshes } = await client.call("part.get", { projectId, part, outline: true });
    const files = await Promise.all((meshes ?? []).map(({ key }) => loadPartMesh(httpBase, projectId, key, deps)));
    if (files.length === 0 || files.some((f) => f === null)) throw new Error("The part's shape is not at hand. The file is not affected.");
    const bodies = files as PartMeshFile[];
    const solids = format === "step" || bodies.length === 1 ? [joined(part, bodies)] : bodies.map((b, i) => joined(`${part}-part${i + 1}`, [b]));
    return { solids, svg: null, coarsened: false };
  };
  return {
    get hello() {
      return client.hello;
    },
    call: ((method: string, params: Partial<RpcParams<"export.preview">>) =>
      method === "export.preview" && params.part != null ? preview(params.projectId!, params.part, params.format ?? "stl") : client.call(method as "export.preview", params as RpcParams<"export.preview">)) as RpcLike["call"],
    on: (topic, fn) => client.on(topic, fn),
    onClose: (fn) => client.onClose(fn),
    close: () => client.close(),
  };
}
