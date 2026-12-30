import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { loadPartMesh, partMeshUrl, type KernelMeshDeps } from "./kernel-source.ts";

const wedge = new Uint8Array(readFileSync(new URL("../../../../../crates/rw-part/tests/mesh/wedge.rwmesh", import.meta.url)));
/** The hash of `wedge`, as `@rw/rw-wasm` and the sidecar compute it. */
const KEY = "7ba4b0bb2c82263510178dd53d19c06ac186a4489323fdc5363d95e993e37a7a";

function deps(over: Partial<KernelMeshDeps> = {}): KernelMeshDeps & { asked: string[] } {
  const asked: string[] = [];
  return {
    asked,
    fetchMesh: (url) => {
      asked.push(url);
      return Promise.resolve(wedge);
    },
    hash: () => Promise.resolve(KEY),
    ...over,
  };
}

describe("the mesh of a custom part", () => {
  it("is fetched by its hash and read", async () => {
    const d = deps();
    const mesh = await loadPartMesh("http://127.0.0.1:9/", "my rocket", KEY, d);
    expect(d.asked).toEqual([`http://127.0.0.1:9/api/projects/my%20rocket/parts/meshes/${KEY}`]);
    expect(mesh?.faces.map((f) => f.label)).toEqual(["top of Extrude 1", "side of Extrude 1, \u00d810"]);
    expect(partMeshUrl("", "p", KEY)).toBe(`/api/projects/p/parts/meshes/${KEY}`);
  });

  it("is refused when it is not the one asked for", async () => {
    const other = "0".repeat(64);
    await expect(loadPartMesh("", "p", other, deps())).rejects.toThrow(`part mesh ${other}: the server sent ${KEY}`);
  });

  it("is null when the cache has let it go", async () => {
    expect(await loadPartMesh("", "p", KEY, deps({ fetchMesh: () => Promise.resolve(null) }))).toBeNull();
  });
});
