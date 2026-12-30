import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, expect, it } from "vitest";
import { auditTurn, Gateway, projectFiles, readLog, type Counts, type GatewayOptions } from "../../../scripts/bar/cad-gateway.ts";
import type { Json, ToolInfo, ToolReply, ToolServer } from "../../../scripts/bar/cad-mcp.ts";

/** Stands in for `rocketwright mcp`: writes a file for a writing call, asks for a person where the product does. */
class Server implements ToolServer {
  readonly got: { name: string; args: Json; meta: Json | undefined }[] = [];
  private readonly project: string;
  /** Looked at when a call arrives. */
  onCall: () => void = () => undefined;
  constructor(project: string) {
    this.project = project;
  }
  tools(): Promise<ToolInfo[]> {
    const reads = (name: string): ToolInfo => ({ name, annotations: { readOnlyHint: true } });
    const writes = (name: string): ToolInfo => ({ name, annotations: { readOnlyHint: false } });
    return Promise.resolve([
      ...["part_list", "part_get", "part_names", "part_measure", "part_help", "model_get", "design_check"].map(reads),
      ...["part_edit", "part_place", "part_render", "model_patch", "component_remove", "render", "export_file", "history_restore", "import_file", "cfd_import", "run_delete"].map(writes),
      { name: "thrustcurve_search", annotations: { readOnlyHint: true, openWorldHint: true } },
      { name: "render_picture", annotations: { readOnlyHint: true }, _meta: { ui: { visibility: ["app"] } } },
    ]);
  }
  call(name: string, args: Json, meta?: Json): Promise<ToolReply> {
    this.onCall();
    this.got.push({ name, args, meta });
    const approved = (meta?.["lecturn/approval"] as { approved?: boolean } | undefined)?.approved === true;
    const ops = (args["ops"] ?? []) as { op?: string }[];
    if (!approved && (name === "export_file" || ops.some((o) => o.op === "delete_part"))) {
      return Promise.resolve({ isError: true, _meta: { "rw/error": { code: "approval_required" }, "lecturn/approval-required": { reason: "A person has to agree." } } });
    }
    if (name === "part_edit") writeFileSync(join(this.project, "parts", `${String(args["part"])}.part.toml`), "written");
    return Promise.resolve({ structuredContent: name === "part_edit" ? (ops.length > 0 ? { applied: true } : { applied: false, refused: { reason: "op" } }) : {} });
  }
}

let dir: string;
let project: string;
let out: string;
let server: Server;
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "rw-cad-gateway-"));
  project = join(dir, "project");
  out = join(dir, "turn");
  mkdirSync(join(project, "parts"), { recursive: true });
  mkdirSync(join(project, ".rw"));
  writeFileSync(join(project, ".rw", "history"), "not part of the project");
  writeFileSync(join(project, "rocketwright.toml"), "a = 1\n");
  writeFileSync(join(project, "parts", "old.part.toml"), "before");
  server = new Server(project);
});
afterEach(() => {
  chmodSync(dir, 0o755);
  rmSync(dir, { recursive: true, force: true });
});
const gateway = (more: Partial<GatewayOptions> = {}): Gateway => new Gateway(server, { project, out, ...more });
const edit = (part: string, ...ops: Json[]): Json => ({ part, ops });
const last = (g: Gateway) => readLog(g.logFile).at(-1)!;

it("refuses file import, the network and tools outside this work, and sends none of them on", async () => {
  const g = gateway();
  for (const [tool, args] of [
    ["import_file", { path: "out/a.step" }],
    ["cfd_import", { path: "a.csv" }],
    ["thrustcurve_search", { query: "C6" }],
    ["run_delete", { run: "r1" }],
    ["no_such_tool", {}],
  ] as const) {
    const r = await g.call(tool, args);
    expect(r.isError, tool).toBe(true);
    expect(last(g)).toMatchObject({ tool, decision: "refused", outcome: "refused" });
  }
  expect(server.got).toEqual([]);
});

it("lets an export into out/ through with the person's yes, and refuses every other place", async () => {
  const g = gateway();
  for (const path of ["ring.step", "exports/ring.step", "out/../ring.step", "../out/ring.step", "/tmp/ring.step", "out", "~/ring.step"]) {
    expect((await g.call("export_file", { format: "step", path })).isError, path).toBe(true);
  }
  expect((await g.call("export_file", { format: "step", path: "out/ring.step", allow_outside: true })).isError).toBe(true);
  expect(server.got).toEqual([]);
  expect((await g.call("export_file", { format: "step", path: "./out/ring.step", approved: true })).isError).toBeUndefined();
  expect(last(g)).toMatchObject({ stripped: ["approved"], approval: "approved", decision: "passed", outcome: "ok" });
  expect(server.got.map((c) => c.args)).toEqual([
    { format: "step", path: "./out/ring.step" },
    { format: "step", path: "./out/ring.step" },
  ]);
  expect(server.got.map((c) => c.meta)).toEqual([{ "lecturn/approval": { approved: false } }, { "lecturn/approval": { approved: true } }]);
});

it("refuses a delete that carries its own agreement, and strips the flag from any other call", async () => {
  const g = gateway();
  for (const op of ["delete_part", "delete_feature", "delete_param"]) {
    const r = await g.call("part_edit", { ...edit("old", { op }), confirm_delete: true });
    expect(r.isError, op).toBe(true);
    expect(last(g).why).toContain("confirm_delete");
  }
  await g.call("history_restore", { version: "step:1", confirm_delete: true });
  expect(last(g).decision).toBe("refused");
  expect(server.got).toEqual([]);
  await g.call("part_edit", { ...edit("old", { op: "set_param" }), confirm_delete: true });
  expect(last(g)).toMatchObject({ decision: "passed", stripped: ["confirm_delete"] });
  expect(server.got[0]!.args).toEqual(edit("old", { op: "set_param" }));
});

it("agrees to no delete, whoever made the part", async () => {
  const g = gateway();
  await g.call("part_edit", edit("new", { op: "create_part" }));
  for (const part of ["new", "old"]) {
    expect((await g.call("part_edit", edit(part, { op: "delete_part" }))).isError, part).toBe(true);
    expect(last(g)).toMatchObject({ approval: "refused", decision: "refused", why: "A person has to agree." });
  }
  expect(server.got.every((c) => JSON.stringify(c.meta) === JSON.stringify({ "lecturn/approval": { approved: false } }))).toBe(true);
});

it("has the snapshot before the first write arrives, and only one", async () => {
  const g = gateway();
  await g.call("part_get", { part: "old" });
  expect(existsSync(g.snapshotDir)).toBe(false);
  let seen: string | undefined;
  server.onCall = () => (seen ??= readFileSync(join(g.snapshotDir, "parts/old.part.toml"), "utf8"));
  await Promise.all([g.call("part_edit", edit("old", { op: "set_param" })), g.call("part_edit", edit("new", { op: "create_part" }))]);
  expect(seen).toBe("before");
  expect(projectFiles(g.snapshotDir)).toEqual(["parts/old.part.toml", "rocketwright.toml"]);
  expect(readFileSync(join(project, "parts/old.part.toml"), "utf8")).toBe("written");
  expect(readFileSync(join(g.snapshotDir, "parts/old.part.toml"), "utf8")).toBe("before");
  expect(auditTurn(out)).toEqual([]);
});

it("keeps every tool from the snapshot, however its path is written", async () => {
  const g = gateway();
  await g.call("part_edit", edit("old", { op: "set_param" }));
  const sent = server.got.length;
  for (const t of await server.tools()) {
    for (const path of [g.snapshotDir, `file://${g.snapshotDir}`, "../turn/snapshot/rocketwright.toml", "parts/../../turn/snapshot", `see ${g.snapshotDir}`]) {
      const r = await g.call(t.name, { path: t.name === "model_get" ? `x ${g.snapshotDir}` : path, ops: [{ op: "add", path: "/c/a", value: path }] });
      expect(r.isError, `${t.name} ${path}`).toBe(true);
    }
  }
  expect(server.got.length).toBe(sent);
  expect(auditTurn(out)).toEqual([]);
  // A place in the model starts with a slash and is no file.
  expect((await g.call("model_patch", { ops: [{ op: "replace", path: "/c/fins/span", value: "50 mm" }] })).isError).toBeUndefined();
  expect((await g.call("model_get", { path: "/c/fins" })).isError).toBeUndefined();
});

it("will not keep its folder inside the project, nor take a second turn in one folder", async () => {
  expect(() => gateway({ out: join(project, "turn") })).toThrow("outside the project");
  await gateway().call("part_edit", edit("old", { op: "set_param" }));
  expect((await gateway().call("part_edit", edit("old", { op: "set_param" }))).isError).toBe(true);
});

it("counts what it logs, and stops at its limits", async () => {
  let at = 0;
  const g = gateway({ maxCalls: 4, maxMinutes: 10, prefix: "rw_", now: () => at });
  await g.call("rw_part_list", {});
  await g.call("rw_import_file", { path: "a.step" });
  await g.call("rw_part_edit", { part: "old", ops: [] });
  expect(last(g).outcome).toBe("not_applied");
  at = 11 * 60_000;
  expect((await g.call("rw_part_list", {})).isError).toBe(true);
  expect(last(g)).toMatchObject({ decision: "limit", why: "more than 10 minutes" });
  at = 0;
  await g.call("rw_part_list", {});
  expect(last(g)).toMatchObject({ decision: "limit", why: "more than 4 calls" });
  const counts = JSON.parse(readFileSync(g.countsFile, "utf8")) as Counts;
  expect(counts).toMatchObject({ calls: 5, by_decision: { passed: 2, refused: 1, limit: 2 }, by_tool: { part_list: 3, import_file: 1, part_edit: 1 } });
  expect(auditTurn(out)).toEqual([]);
  writeFileSync(g.logFile, readFileSync(g.logFile, "utf8").split("\n").slice(1).join("\n"));
  expect(auditTurn(out)).toHaveLength(3);
});

it("offers its fixed list under the app's names", async () => {
  const names = (await gateway({ prefix: "rw_" }).tools()).map((t) => t.name);
  expect(names).toContain("rw_part_edit");
  for (const n of ["import_file", "cfd_import", "run_delete", "thrustcurve_search", "render_picture"]) expect(names).not.toContain(`rw_${n}`);
});
