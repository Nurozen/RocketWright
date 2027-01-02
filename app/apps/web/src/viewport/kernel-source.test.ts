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

/** Nothing is wrong with the file, so nobody is asked to make it again. */
const nobody = (): Promise<never> => Promise.reject(new Error("asked for no reason"));

describe("the mesh of a custom part", () => {
  it("is fetched by its hash and read", async () => {
    const d = deps();
    const mesh = await loadPartMesh("http://127.0.0.1:9/", "my rocket", KEY, d, nobody);
    expect(d.asked).toEqual([`http://127.0.0.1:9/api/projects/my%20rocket/parts/meshes/${KEY}`]);
    expect(mesh?.faces.map((f) => f.label)).toEqual(["top of Extrude 1", "side of Extrude 1, \u00d810"]);
    expect(partMeshUrl("", "p", KEY)).toBe(`/api/projects/p/parts/meshes/${KEY}`);
  });

  it("is refused when it is not the one asked for", async () => {
    const other = "0".repeat(64);
    await expect(loadPartMesh("", "p", other, deps(), () => Promise.resolve())).rejects.toThrow(`part mesh ${other}: the server sent ${KEY}`);
  });

  it("is made again and fetched past the browser's own copy when the file is damaged", async () => {
    let whole = false;
    const fetched: unknown[] = [];
    const d = deps({
      fetchMesh: (_, anew) => {
        fetched.push(anew);
        return Promise.resolve(whole ? wedge : wedge.slice(0, 9));
      },
      hash: (bytes) => Promise.resolve(bytes.length === wedge.length ? KEY : "damaged"),
    });
    const mesh = await loadPartMesh("", "p", KEY, d, async () => void (whole = true));
    expect(mesh?.faces).toHaveLength(2);
    expect(fetched).toEqual([undefined, true]);
  });

  it("is null when the cache has let it go", async () => {
    expect(await loadPartMesh("", "p", KEY, deps({ fetchMesh: () => Promise.resolve(null) }), nobody)).toBeNull();
  });
});
