/**
 * B6: `pnpm --filter @rw/desktop test -- mainRpc`. Electron main's IF10
 * client against the contracts mock server: the seed list, `project.opened`
 * pushes (once per project), calls and their errors, version mismatch, close.
 */
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { afterEach, describe, expect, it } from "vitest";
import { exportConflictOf, RPC_VERSION, type HostShow, type LecturnStatus, type ProjectInfo } from "@rw/contracts";
import { acceptUpgrade, type WsConnection } from "@rw/contracts/ws";
import { SEED_PROJECT_ID, startMockServer, type MockServer } from "@rw/contracts/mock";
import { connectMainRpc, LONG_RPC_METHODS, LONG_RPC_TIMEOUT_MS, MainRpcError, type MainRpc, type MainRpcOptions } from "./mainRpc.ts";

const servers: MockServer[] = [];
const clients: MainRpc[] = [];
afterEach(async () => {
  for (const c of clients.splice(0)) c.close();
  await Promise.all(servers.splice(0).map((s) => s.close()));
});

async function setup(): Promise<{ srv: MockServer; rpc: MainRpc; opened: ProjectInfo[] }> {
  const srv = await startMockServer({ tickMs: 5 });
  servers.push(srv);
  const opened: ProjectInfo[] = [];
  const rpc = await connectMainRpc(srv.url, { onProjectOpened: (p) => opened.push(p) });
  clients.push(rpc);
  return { srv, rpc, opened };
}

/** A bare IF10 server: `hello` with `rpc`, then answers the first `project.list` with no projects. */
async function fakeServer(rpc: string): Promise<{ url: string; closeAll(): void; stop(): Promise<void> }> {
  const conns: WsConnection[] = [];
  const http = createServer();
  http.on("upgrade", (req, socket) => {
    let answered = false;
    acceptUpgrade(req, socket, (conn) => {
      conns.push(conn);
      setImmediate(() => conn.send(JSON.stringify({ kind: "hello", rpc, schema: "rw/1", coreVersion: "0", testHooks: false })));
      return {
        message: (text) => {
          const f = JSON.parse(text) as { id: number; method: string };
          if (f.method !== "project.list" || answered) return;
          answered = true;
          conn.send(JSON.stringify({ kind: "response", id: f.id, ok: true, result: { projects: [] } }));
        },
        close: () => undefined,
      };
    });
  });
  await new Promise<void>((r) => http.listen(0, "127.0.0.1", r));
  const closeAll = (): void => {
    for (const c of conns.splice(0)) c.close();
  };
  return {
    url: `ws://127.0.0.1:${(http.address() as AddressInfo).port}/rpc`,
    closeAll,
    stop: async () => {
      closeAll();
      http.closeAllConnections();
      await new Promise((r) => http.close(r));
    },
  };
}

const until = async (pred: () => boolean, ms = 5_000): Promise<void> => {
  const end = Date.now() + ms;
  while (!pred()) {
    if (Date.now() > end) throw new Error("condition not met in time");
    await new Promise((r) => setTimeout(r, 5));
  }
};

describe("main RPC client: host channel (U35, D11)", () => {
  const ASK = { tool: "project_open", path: "/tmp/rocket" } as const;

  async function hostSetup(onHostRequest?: MainRpcOptions["onHostRequest"]): Promise<MockServer> {
    const srv = await startMockServer({ tickMs: 5 });
    servers.push(srv);
    clients.push(await connectMainRpc(srv.url, { mainToken: "main-secret", ...(onHostRequest === undefined ? {} : { onHostRequest }) }));
    return srv;
  }

  it("registers with the token and sends the handler's answer", async () => {
    const seen: string[] = [];
    const srv = await hostSetup((request) => {
      seen.push(request.path);
      return { accepted: true, displayUnits: { length: "mm" } };
    });
    await expect(srv.mock.requestHost(ASK)).resolves.toMatchObject({ accepted: true, displayUnits: { length: "mm" } });
    expect(seen).toEqual(["/tmp/rocket"]);
  });

  it("stays an ordinary client without a token", async () => {
    const srv = await startMockServer({ tickMs: 5 });
    servers.push(srv);
    clients.push(await connectMainRpc(srv.url, { mainToken: null }));
    await expect(srv.mock.requestHost(ASK)).rejects.toThrow("no host");
  });

  it("refuses when the handler throws or there is none", async () => {
    await expect((await hostSetup()).mock.requestHost(ASK)).resolves.toMatchObject({ accepted: false });
    const broken = await hostSetup(() => {
      throw new Error("dialog failed");
    });
    await expect(broken.mock.requestHost(ASK)).resolves.toMatchObject({ accepted: false });
  });

  it("aborts the handler when the socket closes", async () => {
    const srv = await startMockServer({ tickMs: 5 });
    servers.push(srv);
    let signal: AbortSignal | undefined;
    const rpc = await connectMainRpc(srv.url, {
      mainToken: "main-secret",
      onHostRequest: (_r, s) => {
        signal = s;
        return new Promise(() => undefined);
      },
    });
    const consent = srv.mock.requestHost(ASK);
    await until(() => signal !== undefined);
    expect(signal?.aborted).toBe(false);
    rpc.close();
    expect(signal?.aborted).toBe(true);
    await expect(consent).rejects.toThrow("disconnected");
  });

  it("hands host.show to its handler", async () => {
    const srv = await startMockServer({ tickMs: 5 });
    servers.push(srv);
    const shown: HostShow[] = [];
    clients.push(await connectMainRpc(srv.url, { mainToken: "main-secret", onHostShow: (s) => shown.push(s) }));
    srv.mock.showHost({ projectId: "p1", threadId: "t1" });
    await until(() => shown.length === 1);
    expect(shown).toEqual([{ projectId: "p1", threadId: "t1" }]);
  });

  it("fails the connect when the channel is taken, without echoing the secret", async () => {
    const srv = await hostSetup();
    await expect(connectMainRpc(srv.url, { mainToken: "other-secret" })).rejects.toThrow(/host\.register: forbidden/);
    await expect(connectMainRpc(srv.url, { mainToken: "other-secret" })).rejects.not.toThrow(/other-secret/);
  });
});

describe("main RPC client (B6)", () => {
  it("seeds the open projects from project.list", async () => {
    const { rpc, opened } = await setup();
    expect(opened.map((p) => p.projectId)).toEqual([SEED_PROJECT_ID]);
    expect(rpc.projects().map((p) => p.projectId)).toEqual([SEED_PROJECT_ID]);
  });

  it("hears project.opened from any socket, once per project", async () => {
    const { srv, rpc, opened } = await setup();
    const other = await connectMainRpc(srv.url);
    clients.push(other);
    const p = (await other.call("project.open", { dir: "/tmp/Second Rocket" })).project;
    await until(() => opened.length === 2);
    expect(opened[1]).toEqual(p);
    await other.call("project.open", { dir: "/tmp/Second Rocket" });
    await rpc.call("project.list", {}); // a round trip after the reopen: any push would have landed
    expect(opened.map((x) => x.projectId)).toEqual([SEED_PROJECT_ID, "second-rocket"]);
    expect(rpc.projects()).toEqual(opened);
  });

  it("forgets a closed project, so opening it again is heard again, and follows a rename", async () => {
    const { srv, rpc, opened } = await setup();
    const other = await connectMainRpc(srv.url);
    clients.push(other);
    const p = (await other.call("project.open", { dir: "/tmp/Second Rocket" })).project;
    await until(() => opened.length === 2);
    await other.call("project.rename", { projectId: p.projectId, name: "Renamed" });
    await until(() => rpc.projects().some((x) => x.name === "Renamed"));
    await other.call("project.close", { projectId: p.projectId });
    await until(() => rpc.projects().length === 1);
    await other.call("project.open", { dir: "/tmp/Second Rocket" });
    await until(() => opened.length === 3);
    expect(opened.map((x) => x.projectId)).toEqual([SEED_PROJECT_ID, "second-rocket", "second-rocket"]);
  });

  it("reports every change to the open projects, so the native menu can rebuild Recent", async () => {
    const srv = await startMockServer({ tickMs: 5 });
    servers.push(srv);
    let changes = 0;
    const rpc = await connectMainRpc(srv.url, { onProjectsChanged: () => (changes += 1) });
    clients.push(rpc);
    const other = await connectMainRpc(srv.url);
    clients.push(other);
    const p = (await other.call("project.open", { dir: "/tmp/Second Rocket" })).project;
    await until(() => changes === 1);
    await other.call("project.close", { projectId: p.projectId });
    await until(() => changes === 2);
    expect(rpc.projects().map((x) => x.projectId)).toEqual([SEED_PROJECT_ID]);
  });

  it("keeps the last lecturn.status and reports each push, live switches included (B10, D25)", async () => {
    const srv = await startMockServer({ tickMs: 5 });
    servers.push(srv);
    const seen: LecturnStatus[] = [];
    const rpc = await connectMainRpc(srv.url, { onLecturnStatus: (s) => seen.push(s) });
    clients.push(rpc);
    await until(() => seen.length === 1);
    expect(rpc.lecturnStatus()).toMatchObject({ state: expect.any(String) });
    srv.mock.lecturnSwitch("user-server");
    await until(() => seen.length === 2);
    expect(rpc.lecturnStatus()).toMatchObject({ mode: "user-server", switched: { environmentId: expect.any(String), projects: { [SEED_PROJECT_ID]: expect.any(String) } } });
  });

  it("calls methods and rejects error responses with the RPC code", async () => {
    const { rpc } = await setup();
    const target = await rpc.call("embed.target", { projectId: SEED_PROJECT_ID });
    expect(target).toMatchObject({ token: expect.any(String), expiresAt: expect.any(String) });
    const err = await rpc.call("embed.target", { projectId: "nope" }).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(MainRpcError);
    expect((err as MainRpcError).code).toBe("not_found");
    expect((err as MainRpcError).api).toBeUndefined();
  });

  it("keeps the sidecar's own error, so main can tell a refused export (A3) from a failure", () => {
    const err = new MainRpcError("export.file", { code: "api_error", message: "the model changed", api: { code: "conflict", message: "the model changed after this export was approved; nothing written" } });
    expect(err.code).toBe("api_error");
    expect(err.api?.code).toBe("conflict");
    expect(exportConflictOf(err)).toBe("the model changed after this export was approved; nothing written");
    expect(exportConflictOf(new MainRpcError("export.file", { code: "api_error", message: "no", api: { code: "invalid_input", message: "no" } }))).toBeNull();
  });

  it("fails pending and later calls once the socket closes", async () => {
    const fake = await fakeServer(RPC_VERSION);
    try {
      let closed = 0;
      const rpc = await connectMainRpc(fake.url, { onClose: () => closed++ });
      clients.push(rpc);
      const hanging = rpc.call("project.list", {}); // the fake answers only the first project.list
      fake.closeAll();
      await expect(hanging).rejects.toThrow(/closed/);
      await until(() => closed === 1);
      await expect(rpc.call("project.list", {})).rejects.toThrow(/closed/);
    } finally {
      await fake.stop();
    }
  });

  it("gives a part export the long deadline and anything else the usual one", async () => {
    expect(LONG_RPC_METHODS).toEqual(["export.file", "export.preview"]);
    expect(LONG_RPC_TIMEOUT_MS).toBeGreaterThan(300_000);
    const fake = await fakeServer(RPC_VERSION);
    try {
      const rpc = await connectMainRpc(fake.url, { requestTimeoutMs: 40, longRequestTimeoutMs: 400 });
      clients.push(rpc);
      const started = Date.now();
      let exportSettled = false;
      // The fake answers neither.
      const exporting = rpc.call("export.file", { projectId: "p", format: "stl", components: ["fins"], dry_run: true }).finally(() => (exportSettled = true));
      exporting.catch(() => undefined);
      await expect(rpc.call("project.list", {})).rejects.toThrow("project.list: no response within 40 ms");
      expect(exportSettled, "the export is still waiting after the short deadline").toBe(false);
      await expect(exporting).rejects.toThrow("export.file: no response within 400 ms");
      expect(Date.now() - started).toBeGreaterThanOrEqual(390);
    } finally {
      await fake.stop();
    }
  });

  it("refuses a server that speaks another RPC version", async () => {
    const fake = await fakeServer("rw-rpc/0");
    try {
      await expect(connectMainRpc(fake.url, { timeoutMs: 5_000 })).rejects.toThrow(/version mismatch/);
    } finally {
      await fake.stop();
    }
  });
});
