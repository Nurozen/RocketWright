/** How a custom part would fit where the page holds it, before it is placed: through the app server and a real sidecar with the stand-in for a CAD worker. */
import { rmSync } from "node:fs";
import type { PatchOp } from "@rw/contracts";
import { TestClient, makeValidator } from "@rw/contracts/mock/harness";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { AppServer } from "../src/rpc/AppServer.ts";
import { sidecarBin, standInWorker, tempProject } from "./helpers/harness.ts";

describe("a placement that is not written yet", () => {
  let server: AppServer;
  let app: TestClient;
  let dir: string;
  let projectId: string;
  const worker = process.env.RW_CAD_WORKER;

  beforeAll(async () => {
    process.env.RW_CAD_WORKER = standInWorker();
    dir = tempProject("rwplace", "fixtures/night-launch-with-sled");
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

  it("is checked against the solids when the dry run asks, and only then", async () => {
    const ops: PatchOp[] = [{ op: "add", path: "/c/sled/attach/offset", value: "5 mm" }];
    const plain = await app.call("model.patch", { projectId, ops, dry_run: true });
    expect(plain.solids ?? null).toBeNull();
    const asked = await app.call("model.patch", { projectId, ops, dry_run: true, solids: true });
    expect(asked.step ?? null).toBeNull();
    expect(asked.solids).toMatchObject({ state: "done" });
    expect(asked.solids!.fits!.map((f) => f.a.component)).toEqual(["sled"]);
  });
});
