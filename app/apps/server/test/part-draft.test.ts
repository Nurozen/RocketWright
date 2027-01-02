/**
 * Which parts a window has unsaved changes to, as an agent is told it: through
 * the app server and a real sidecar, with the agent's tool server beside it.
 */
import { rmSync } from "node:fs";
import type { schema } from "@rw/contracts";
import { Client } from "@modelcontextprotocol/client";
import { StdioClientTransport } from "@modelcontextprotocol/client/stdio";
import { TestClient, makeValidator } from "@rw/contracts/mock/harness";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { AppServer } from "../src/rpc/AppServer.ts";
import { sidecarEnv } from "../src/sidecar/SidecarClient.ts";
import { sidecarBin, standInWorker, tempProject } from "./helpers/harness.ts";

describe("the drafts of a window", () => {
  let server: AppServer;
  let app: TestClient;
  let agent: Client;
  let dir: string;
  let projectId: string;
  let names = 0;
  const worker = process.env.RW_CAD_WORKER;
  /** What an agent's edit of the part is told of a draft on it. */
  const told = async (): Promise<boolean> => {
    const r = await agent.callTool({ name: "part_edit", arguments: { part: "sled", ops: [{ op: "describe_part", name: `Sled ${++names}` }] } });
    expect(r.isError ?? false, JSON.stringify(r.content)).toBe(false);
    return (r.structuredContent as unknown as schema.PartEditOut).draft_open;
  };
  const subscribe = async (): Promise<string> => (await app.call("project.subscribe", { projectId })).subscriptionId;

  beforeAll(async () => {
    process.env.RW_CAD_WORKER = standInWorker();
    dir = tempProject("rwdraft", "fixtures/night-launch-with-sled");
    server = await AppServer.start({ bin: sidecarBin(), stderr: "ignore", jobPollMs: 50 });
    app = await TestClient.connect(server.rpcUrl, makeValidator());
    projectId = (await app.call("project.open", { dir })).project.projectId;
    agent = new Client({ name: "agent", version: "0" }, { capabilities: {} });
    await agent.connect(new StdioClientTransport({ command: sidecarBin(), args: ["mcp", "--project", dir], cwd: dir, env: sidecarEnv(), stderr: "ignore" }));
  }, 600_000);

  afterAll(async () => {
    await agent?.close();
    app?.close();
    await server?.close();
    if (worker === undefined) delete process.env.RW_CAD_WORKER;
    else process.env.RW_CAD_WORKER = worker;
    if (dir !== undefined) rmSync(dir, { recursive: true, force: true });
  }, 60_000);

  it("are gone once it has left the project, though its connection and the project stay open", async () => {
    const [first, second] = [await subscribe(), await subscribe()];
    await app.call("part.draft", { projectId, parts: ["sled"] });
    expect(await told()).toBe(true);
    // It still looks at the project by the other one.
    await app.call("project.unsubscribe", { subscriptionId: first });
    expect(await told()).toBe(true);
    await app.call("project.unsubscribe", { subscriptionId: second });
    // One question is an edit of the part, which alone takes over a second on a busy machine: more than poll allows by itself.
    await expect.poll(told, { timeout: 20_000 }).toBe(false);
    // Back in it, with nothing of its own to say yet.
    await subscribe();
    expect(await told()).toBe(false);
  });
});
