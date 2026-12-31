/**
 * R12.1, M6: `pnpm --filter @rw/server test -- part-approval`. A call that
 * takes away most of a custom part, made as Lecturn makes it: the tool server
 * the app registered (`rocketwrightRegistration`), started beside the app's
 * own sidecar on an open project, the call sent unapproved, the person asked
 * with the reason that comes back, and the same call sent again with the
 * request they answered. The parts are built by the tests' stand-in worker.
 */
import { existsSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { Client } from "@modelcontextprotocol/client";
import { StdioClientTransport } from "@modelcontextprotocol/client/stdio";
import { TestClient, makeValidator } from "@rw/contracts/mock/harness";
import { afterAll, beforeAll, beforeEach, describe, expect, it } from "vitest";
import { rocketwrightRegistration } from "../src/lecturn/registration.ts";
import { AppServer } from "../src/rpc/AppServer.ts";
import { sidecarEnv } from "../src/sidecar/SidecarClient.ts";
import { sidecarBin, standInWorker, tempProject } from "./helpers/harness.ts";

type Args = Record<string, unknown>;
interface Answer {
  /** `rw/error` code, or null when the call ran. */
  code: string | null;
  /** What the person was asked, when they were. */
  asked: string | null;
  text: string;
}

/** Lecturn's side of one app tool call (its `AppToolkit.call`): ask at most once, then send the call again. */
class LecturnCalls {
  private requests = 0;
  private readonly client: Client;
  private readonly root: string;
  private constructor(client: Client, root: string) {
    this.client = client;
    this.root = root;
  }

  static async start(root: string): Promise<LecturnCalls> {
    const { headlessTools } = rocketwrightRegistration({ bin: sidecarBin() });
    if (headlessTools === undefined) throw new Error("no headless tools registered");
    const at = (s: string): string => s.replaceAll("{workspaceRoot}", root);
    const client = new Client({ name: "lecturn", version: "0" }, { capabilities: {} });
    await client.connect(new StdioClientTransport({ command: headlessTools.command, args: (headlessTools.args ?? []).map(at), cwd: root, env: sidecarEnv(), stderr: "ignore" }));
    return new LecturnCalls(client, root);
  }

  close(): Promise<void> {
    return this.client.close();
  }

  private async send(name: string, args: Args, approval: Args): Promise<{ error: { code: string; message: string } | undefined; reason: string | undefined; text: string }> {
    const context = { projectId: "p1", threadId: "t1", workspaceRoot: this.root, turnId: "turn-1" };
    const r = await this.client.callTool({ name, arguments: args, _meta: { "lecturn/context": context, "lecturn/approval": approval } });
    const meta = (r._meta ?? {}) as { "rw/error"?: { code: string; message: string }; "lecturn/approval-required"?: { reason: string } };
    return { error: meta["rw/error"], reason: meta["lecturn/approval-required"]?.reason, text: JSON.stringify(r.structuredContent ?? r.content) };
  }

  /** Runs a tool in a supervised thread; `answer` is the person at the prompt, who says yes unless it throws. */
  async call(name: string, args: Args, answer: () => unknown = () => undefined): Promise<Answer> {
    const first = await this.send(name, args, { approved: false });
    if (first.reason === undefined) return { code: first.error?.code ?? null, asked: null, text: first.text };
    expect(first.error?.code).toBe("approval_required");
    await answer();
    const again = await this.send(name, args, { approved: true, requestId: `r${++this.requests}` });
    // One prompt for each call: a second request could not be raised.
    expect(again.reason).toBeUndefined();
    return { code: again.error?.code ?? null, asked: first.reason, text: again.text };
  }
}

const slab = (name: string, height: string): object => ({ op: "add_feature", name, feature: { kind: "extrude", profiles: { sketch: "Outline" }, distance: height } });
const SHROUD = [
  { op: "create_part", name: "Shroud" },
  {
    op: "add_feature",
    name: "Outline",
    feature: {
      kind: "sketch",
      on: { plane: "xy" },
      entities: [
        { id: "middle", type: "point", at: [0, 0] },
        { id: "rim", type: "circle", center: "middle", radius: 10 },
      ],
      constraints: [{ type: "coincident", of: ["middle", "origin"] }],
      dimensions: [{ name: "Bore", type: "diameter", of: ["rim"], value: "20 mm" }],
    },
  },
  slab("Wall", "20 mm"),
  slab("Ledge", "2 mm"),
];
const drop = (...features: string[]): Args => ({ part: "shroud", ops: features.map((feature) => ({ op: "delete_feature", feature })) });

describe("deleting custom parts through Lecturn's approval", () => {
  let server: AppServer;
  let app: TestClient;
  let lecturn: LecturnCalls;
  let dir: string;
  let projectId: string;
  let without: string;
  const worker = process.env.RW_CAD_WORKER;
  const file = (): string => join(dir, "parts/shroud.part.toml");
  const has = (feature: string): boolean => readFileSync(file(), "utf8").includes(`name = "${feature}"`);
  const steps = async (): Promise<number> => ((await server.project(projectId).sidecar.callTool("history_list", { limit: 1 }, {})).structuredContent as { steps: { seq: number }[] }).steps[0]!.seq;
  /** An edit the person makes in the window meanwhile. */
  const edit = (ops: unknown[]) => app.call("part.edit", { projectId, part: "shroud", ops: ops as never });

  beforeAll(async () => {
    process.env.RW_CAD_WORKER = standInWorker();
    dir = tempProject("rwappr", "fixtures/simple");
    server = await AppServer.start({ bin: sidecarBin(), stderr: "ignore", jobPollMs: 50 });
    app = await TestClient.connect(server.rpcUrl, makeValidator());
    projectId = (await app.call("project.open", { dir })).project.projectId;
    const renamed = await app.call("model.patch", { projectId, ops: [{ op: "add", path: "/name", value: "Without parts" }] });
    without = renamed.step!;
    lecturn = await LecturnCalls.start(dir);
  }, 600_000);

  afterAll(async () => {
    await lecturn?.close();
    app?.close();
    await server?.close();
    if (worker === undefined) delete process.env.RW_CAD_WORKER;
    else process.env.RW_CAD_WORKER = worker;
    if (dir !== undefined) rmSync(dir, { recursive: true, force: true });
  });

  beforeEach(async () => {
    if (existsSync(file())) await edit([{ op: "delete_part" }]);
    expect(await edit(SHROUD)).toMatchObject({ applied: true });
  });

  it("asks about more than half of the features, and deletes them once the person agrees", async () => {
    expect(await lecturn.call("part_edit", drop("Ledge"))).toMatchObject({ code: null, asked: null });
    await edit([slab("Ledge", "2 mm")]);
    expect(await lecturn.call("part_edit", drop("Wall", "Ledge"))).toMatchObject({ code: null, asked: "Deletes 2 of 3 features of Shroud" });
    expect([has("Outline"), has("Wall"), has("Ledge")]).toEqual([true, false, false]);
  });

  it("holds an approval to the project the person was asked about", async () => {
    const before = await steps();
    const r = await lecturn.call("part_edit", drop("Wall", "Ledge"), () => edit([{ op: "describe_part", description: "Moved on" }]));
    expect(r).toMatchObject({ code: "conflict", asked: "Deletes 2 of 3 features of Shroud" });
    expect(r.text).toContain("nothing is written");
    expect([has("Wall"), has("Ledge"), await steps()]).toEqual([true, true, before + 1]);
    // Sent afresh, the person is asked about it as it is.
    expect(await lecturn.call("part_edit", drop("Wall", "Ledge"))).toMatchObject({ code: null });
  });

  it("asks before a restore drops a part, and holds that approval too", async () => {
    const back = { version: without };
    const asked = `Restoring ${without} deletes the part Shroud`;
    const moved = await lecturn.call("history_restore", back, () => edit([{ op: "describe_part", description: "Moved on" }]));
    expect(moved).toMatchObject({ code: "conflict", asked });
    expect(existsSync(file())).toBe(true);
    expect(await lecturn.call("history_restore", back)).toMatchObject({ code: null, asked });
    expect(existsSync(file())).toBe(false);
  });

  it("writes nothing of an approved delete whose part loses features while it is built", async () => {
    await edit([{ op: "describe_part", description: "double: slow 3000" }]);
    const before = await steps();
    let person: Promise<unknown> = Promise.resolve();
    const r = await lecturn.call("part_edit", drop("Wall", "Ledge"), () => {
      // The window's edit is built at once, in a worker of its own.
      person = new Promise((ok) => setTimeout(ok, 700)).then(() => edit([{ op: "describe_part", description: "" }, { op: "delete_feature", feature: "Ledge" }]));
    });
    expect(await person).toMatchObject({ applied: true });
    expect(r).toMatchObject({ code: "conflict", asked: "Deletes 2 of 3 features of Shroud" });
    expect([has("Outline"), has("Wall"), has("Ledge"), await steps()]).toEqual([true, true, false, before + 1]);
  });

  it("does not hold up the person's own delete, or undo, in the window", async () => {
    const made = await steps();
    expect(await edit([{ op: "delete_part" }])).toMatchObject({ applied: true });
    await app.call("history.restore", { projectId, version: `step:${made}` });
    expect(existsSync(file())).toBe(true);
    await app.call("history.restore", { projectId, version: without });
    expect(existsSync(file())).toBe(false);
  });

  it("refuses each where nobody can be asked, unless the call says that somebody was", async () => {
    // Plain MCP, as another client would call: no Lecturn, no approval.
    const plain = server.project(projectId).sidecar;
    const code = async (name: string, args: Args): Promise<unknown> => {
      const r = await plain.callTool(name, args, { "rw/origin": "mcp" });
      return (r._meta as Record<string, { code?: string }> | undefined)?.["rw/error"]?.code ?? null;
    };
    const calls: [string, Args][] = [
      ["part_edit", drop("Wall", "Ledge")],
      ["part_edit", { part: "shroud", ops: [{ op: "delete_part" }] }],
      ["history_restore", { version: without }],
    ];
    for (const [name, args] of calls) expect(await code(name, args)).toBe("approval_required");
    expect([has("Outline"), has("Wall"), has("Ledge")]).toEqual([true, true, true]);
    const [most, , back] = calls;
    for (const [name, args] of [most!, back!]) expect(await code(name, { ...args, confirm_delete: true })).toBeNull();
    expect(existsSync(file())).toBe(false);
  });
});
