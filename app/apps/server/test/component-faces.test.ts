/** The faces of one of the rocket's own components, and the mesh a person picks one on: through the app server and a real sidecar with the stand-in for a CAD worker. */
import { rmSync } from "node:fs";
import { TestClient, makeValidator } from "@rw/contracts/mock/harness";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { AppServer } from "../src/rpc/AppServer.ts";
import { sidecarBin, standInWorker, tempProject } from "./helpers/harness.ts";

describe("the faces of a component", () => {
  let server: AppServer;
  let app: TestClient;
  let dir: string;
  let projectId: string;
  const worker = process.env.RW_CAD_WORKER;

  beforeAll(async () => {
    process.env.RW_CAD_WORKER = standInWorker();
    dir = tempProject("rwfaces", "fixtures/night-launch-with-sled");
    server = await AppServer.start({ bin: sidecarBin(), stderr: "ignore", jobPollMs: 50 });
    app = await TestClient.connect(server.rpcUrl, makeValidator());
    projectId = (await app.call("project.open", { dir })).project.projectId;
  }, 600_000);

  afterAll(async () => {
    app?.close();
    await server?.close();
    if (worker === undefined) delete process.env.RW_CAD_WORKER;
    else process.env.RW_CAD_WORKER = worker;
    if (dir !== undefined) rmSync(dir, { recursive: true, force: true });
  }, 60_000);

  it("come with their frames and a mesh the page can fetch", async () => {
    const out = await app.call("component.faces", { projectId, component: "airframe" });
    expect(out.note ?? null).toBeNull();
    expect(out.faces.map((f) => f.name).sort()).toEqual(["aft", "bore", "fore", "outer"]);
    for (const f of out.faces) expect(f.frame?.z, f.name).toHaveLength(3);
    expect(out.mesh?.body).toBe("airframe");
    const mesh = await fetch(new URL(`/api/projects/${projectId}/parts/meshes/${out.mesh!.key}`, server.url));
    expect(mesh.status).toBe(200);
    expect((await mesh.arrayBuffer()).byteLength).toBe(out.mesh!.bytes);
  });

  it("can be projected into a sketch the part does not have yet", async () => {
    const out = await app.call("component.outlines", { projectId, component: "airframe", part: "sled", sketch: { on: { plane: "yz" } } });
    expect(out).toMatchObject({ component: "airframe", part: "sled", frame: { normal: [1, 0, 0] }, rocket: { origin_mm: [0, 0, 0] } });
    // The stand-in draws nothing of what is projected.
    expect(out.left?.map((l) => l.name).sort()).toEqual(["aft", "fore"]);
  });

  it("are not those of a custom part", async () => {
    await expect(app.call("component.faces", { projectId, component: "sled" })).rejects.toMatchObject({ message: expect.stringContaining("is the custom part") });
  });
});
