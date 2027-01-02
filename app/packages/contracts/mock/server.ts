/**
 * M1.6b mock RPC server: serves IF10 (`src/rpc.ts`) from
 * `fixtures/contracts/` so web work proceeds without the sidecar (R6.1).
 *
 * - Every method answers with fixture payloads (copies with only the fields
 *   the server owns changed: hashes, ids, step numbers, job and run states).
 * - Scripted `resources/updated`: a mutation (UI patch, restore, script
 *   step) maps its sidecar resource URIs to snapshot keys and
 *   pushes one `project.patch` per subscription, as the real mirror does.
 * - Scripted jobs: `sim.run` goes queued → running → complete (or cancelled).
 * - A fake Lecturn connection (B8): `lecturn.status`, `embed.threads` (one
 *   seeded thread per project), `embed.*` answers, and a live switch
 *   (`lecturnSwitch`). The agent is Lecturn's: B17 removed the old chat's
 *   scripted turns (`thread.*`, `approval.*`).
 * - Broker (IF11): the registered host gets `broker.request` pushes; test
 *   hooks (`test.call`) are rejected unless `testHooks` (I12).
 * - Series CSV over HTTP at SERIES_PATH (G §4.2), events at EVENTS_PATH.
 *
 * Run: `pnpm --filter @rw/contracts mock [--port N] [--tick ms] [--script f.json] [--demo] [--test-hooks] [--zero-projects]`.
 * It prints `RW_RPC_URL=ws://127.0.0.1:<port>/rpc`. Port 0 (default) picks a free port.
 */
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { basename } from "node:path";
import { pathToFileURL } from "node:url";
import { TEST_HOOK_OPS } from "../src/broker.ts";
import type { BrokerArgs, BrokerCapabilities, BrokerOp, BrokerRequest, BrokerResponse } from "../src/broker.ts";
import { RPC_METHODS, RPC_PATH, RPC_VERSION } from "../src/rpc.ts";
import { encodePreviewSolid } from "../src/exportPreview.ts";
import type {
  EmbedTarget,
  EmbedThread,
  LecturnStatus,
  ProjectInfo,
  ProjectPatch,
  ProjectSnapshot,
  RpcError,
  RpcMethod,
  RpcParams,
  RpcResult,
  RpcTopic,
  RpcTopics,
  ServerFrame,
  SidecarState,
  SnapshotKey,
} from "../src/rpc.ts";
import { SCHEMA_VERSION } from "../src/types.ts";
import type {
  CheckReport,
  CompareOut,
  ModelGetOut,
  EvaluatedModel,
  HistoryListOut,
  HistoryStep,
  JobInfo,
  JsonObject,
  JsonValue,
  MutationOut,
  ProjectFiles,
  Revision,
  RunListOut,
  SimulateOut,
} from "../src/types.ts";
import type { CfdImportOut, ComponentFacesOut, ComponentOutlinesOut, EngineDesignOut, ExportOut, ImportOut, LibrarySearchOut, MotorSearchOut, Origin, PartEditOut, PartGetOut, PartHelpOut, PartImportBodyOut, PartListOut, PartMeasureOut, PartNamesOut, PartSketchOut, RenderResult, ThrustCurve, ThrustcurveFetchOut, ThrustcurveSearchOut } from "../src/generated/types.ts";
import type { HostRequest, HostResponse, HostShow } from "../src/projectTools.ts";
import { PROJECT_TEMPLATES } from "../src/projectTools.ts";
import { clone, DEFAULT_FIXTURES_DIR, type FixtureSet, loadFixtures } from "./fixtures.ts";
import { acceptUpgrade } from "./ws.ts";

/** One `rw://runs/index` entry. */
type RunListEntry = RunListOut["runs"][number];

// ---- options and scripts --------------------------------------------------------

/** Sidecar resource URIs whose `resources/updated` the server mirrors. */
export type ResourceUri =
  | "rw://project/model"
  | "rw://project/check"
  | "rw://project/files"
  | "rw://project/history"
  | "rw://runs/index"
  | `rw://runs/${string}/summary`
  | `rw://jobs/${string}`;

/** Snapshot keys a resource refreshes. */
export function snapshotKeysFor(uri: ResourceUri): SnapshotKey[] {
  if (uri === "rw://project/model") return ["evaluated"];
  if (uri === "rw://project/check") return ["check"];
  if (uri === "rw://project/files") return ["files"];
  if (uri === "rw://project/history") return ["history"];
  if (uri === "rw://runs/index" || uri.startsWith("rw://runs/")) return ["runs"];
  if (uri.startsWith("rw://jobs/")) return ["jobs"];
  throw new Error(`unknown resource ${uri}`);
}

/** The URIs a committed model change touches. */
export const COMMIT_URIS: ResourceUri[] = ["rw://project/model", "rw://project/check", "rw://project/files", "rw://project/history", "rw://runs/index"];

type SnapshotData = { [K in SnapshotKey]?: ProjectSnapshot[K] };

/**
 * One scripted event, played `afterMs` after the target project's first
 * `project.subscribe`. `commit` records an external edit (origin `watcher`)
 * and implies COMMIT_URIS; `set` replaces snapshot keys; `sidecar` changes the
 * sidecar state. Then `uris` (plus implied ones) are pushed as one patch.
 */
export interface ScriptStep {
  afterMs: number;
  projectId?: string;
  uris?: ResourceUri[];
  commit?: string;
  set?: SnapshotData;
  sidecar?: SidecarState;
}

/** `--demo`: an external edit, then a sidecar restart blip. */
export const DEMO_SCRIPT: ScriptStep[] = [
  { afterMs: 3000, commit: "Edit rocket.rw.toml" },
  { afterMs: 6000, sidecar: "restarting" },
  { afterMs: 6500, sidecar: "ready" },
];

export interface MockOptions {
  fixturesDir?: string;
  /** Accept `test.call` (default: `RW_TEST_HOOKS=1`). */
  testHooks?: boolean;
  /** Delay between scripted job and turn steps (default 150 ms). */
  tickMs?: number;
  script?: ScriptStep[];
  /** Start with no project open, as a fresh desktop launch does (default: the seeded project). */
  zeroProjects?: boolean;
  /** How long a broker request waits for `broker.respond` (default 10 s). */
  brokerTimeoutMs?: number;
  coreVersion?: string;
}

export const MOCK_CORE_VERSION = "0.0.0-mock";
/** `export.preview`'s block: 20 x 20 x 10 mm, eight corners, twelve outward triangles. */
export const MOCK_BLOCK = {
  positions: [0, 0, 0, 20, 0, 0, 20, 20, 0, 0, 20, 0, 0, 0, 10, 20, 0, 10, 20, 20, 10, 0, 20, 10],
  indices: [0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7, 6, 3, 0, 4, 3, 4, 7],
} as const;
const MOCK_PREVIEW_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" width="60mm" height="40mm" viewBox="0 0 60 40"><path d="M0 40 L60 40 L40 0 L0 0 Z" fill="none" stroke="#000" stroke-width="0.1"/></svg>';
export const SEED_PROJECT_ID = "research-vehicle";
/** `project.defaults`. */
export const MOCK_DEFAULT_LOCATION = "/mock/Documents/RocketWright";
/** Logical clock origin (2026-10-15T14:00:00Z); UI ordering only. */
const CLOCK0 = Date.UTC(2026, 9, 15, 14, 0, 0);

// ---- errors and helpers ---------------------------------------------------------

class RpcFail extends Error {
  readonly code: RpcError["code"];
  constructor(code: RpcError["code"], message: string) {
    super(message);
    this.code = code;
  }
}

class Aborted extends Error {}

/**
 * What the mock pretends a closed folder holds, by its name's start, so web
 * tests can reach every R0.4 branch: `not-a-project…` has files and no
 * project, `empty…` is empty, anything else does not exist yet.
 */
function inspectFolder(dir: string): "missing" | "empty" | "folder" {
  const name = basename(dir);
  if (name.startsWith("not-a-project")) return "folder";
  return name.startsWith("empty") ? "empty" : "missing";
}

const sha256 = (s: string): string => createHash("sha256").update(s).digest("hex");
const sha1 = (s: string): string => createHash("sha1").update(s).digest("hex");

function str(params: JsonObject, key: string, optional = false): string | undefined {
  const v = params[key];
  if (v === undefined && optional) return undefined;
  if (typeof v !== "string" || v === "") throw new RpcFail("invalid_params", `${key}: expected a non-empty string`);
  return v;
}

function bool(params: JsonObject, key: string): boolean {
  const v = params[key];
  if (v === undefined) return false;
  if (typeof v !== "boolean") throw new RpcFail("invalid_params", `${key}: expected a boolean`);
  return v;
}

function isObject(v: unknown): v is JsonObject {
  return v !== null && typeof v === "object" && !Array.isArray(v);
}

// ---- state ----------------------------------------------------------------------

interface Conn {
  id: number;
  send(frame: ServerFrame): void;
  subs: Set<string>;
}

type Sub = { conn: Conn; projectId: string; kind: "project" };

interface JobState {
  ctl: AbortController;
  /** The run entry before the job started (`null`: the sim had none). */
  prevRun: RunListEntry | null;
}

interface ProjectState {
  info: ProjectInfo;
  snap: ProjectSnapshot;
  /** Head step number. */
  seq: number;
  jobs: Map<string, JobState>;
  scripted: boolean;
  /** The project's Lecturn threads (`embed.threads`), newest first. */
  embedThreads: EmbedThread[];
}

interface Host {
  conn: Conn;
  hostId: string;
  capabilities: BrokerCapabilities;
}

/** A transport-free mock: feed it client frames, it calls `send` with server frames. */
export class MockRpc {
  readonly fixtures: FixtureSet;
  readonly testHooks: boolean;
  private readonly tickMs: number;
  private readonly brokerTimeoutMs: number;
  private readonly coreVersion: string;
  private readonly script: ScriptStep[];
  private readonly life = new AbortController();
  private readonly timers = new Set<ReturnType<typeof setTimeout>>();
  private readonly projects = new Map<string, ProjectState>();
  private readonly subs = new Map<string, Sub>();
  private readonly conns = new Set<Conn>();
  private readonly hosts = new Map<string, Host>();
  private readonly broker = new Map<string, (r: BrokerResponse) => void>();
  /** The socket that claimed the host channel (D11; the mock accepts any token). */
  private hostConn: Conn | null = null;
  private readonly hostPending = new Map<string, { resolve: (r: HostResponse) => void; reject: (e: Error) => void }>();
  private counter = 0;
  /** M3.6 thumbnails: `<model_hash>/<id>` -> PNG base64. */
  private readonly thumbs = new Map<string, string>();
  private clock = 0;
  private jobSeq = 7;
  /** The fake Lecturn connection (B8): always connected, on the sidecar until `lecturnSwitch`. */
  private lecturn: LecturnStatus = { state: "connected", mode: "sidecar", pairing: "none" };
  /** The last `embed.setHostContext` text per project ("" cleared). */
  readonly hostContexts = new Map<string, string>();
  /** Bumped on each `lecturnSwitch`: Lecturn ids differ per server. */
  private lecturnEnv = 1;

  constructor(opts: MockOptions = {}) {
    this.fixtures = loadFixtures(opts.fixturesDir ?? DEFAULT_FIXTURES_DIR);
    this.testHooks = opts.testHooks ?? process.env.RW_TEST_HOOKS === "1";
    this.tickMs = opts.tickMs ?? 150;
    this.brokerTimeoutMs = opts.brokerTimeoutMs ?? 10_000;
    this.coreVersion = opts.coreVersion ?? MOCK_CORE_VERSION;
    this.script = opts.script ?? [];
    if (opts.zeroProjects !== true) this.addProject(`/mock/${SEED_PROJECT_ID}`, SEED_PROJECT_ID);
  }

  // ---- public API (tests, CLI) ----

  /** Opens a client; the hello frame is sent at once. */
  connect(send: (frame: ServerFrame) => void): { receive(frame: string | object): void; close(): void } {
    const conn: Conn = { id: ++this.counter, send, subs: new Set() };
    this.conns.add(conn);
    send({ kind: "hello", rpc: RPC_VERSION, schema: SCHEMA_VERSION, coreVersion: this.coreVersion, testHooks: this.testHooks });
    // As the app server does: the Lecturn state, then each project's Lecturn threads.
    this.push(conn, "lecturn.status", this.lecturnStatus());
    for (const p of this.projects.values()) this.push(conn, "embed.threads", { projectId: p.info.projectId, threads: p.embedThreads });
    return {
      receive: (frame) => void this.receive(conn, frame),
      close: () => this.disconnect(conn),
    };
  }

  /**
   * Plays a Lecturn live switch (D25) to `mode`: every project's Lecturn ids
   * change, `lecturn.status` carries the maps, and each project's
   * `embed.threads` follows with the new ids.
   */
  lecturnSwitch(mode: "sidecar" | "user-server" = "user-server"): void {
    const env = ++this.lecturnEnv;
    const projects: Record<string, string> = {};
    const threadIdMap: Record<string, string> = {};
    for (const p of this.projects.values()) {
      projects[p.info.projectId] = `lp-${env}-${p.info.projectId}`;
      p.embedThreads = p.embedThreads.map((t) => {
        const threadId = `${t.threadId.replace(/^lt-\d+-/, "")}`;
        const next = `lt-${env}-${threadId}`;
        threadIdMap[t.threadId] = next;
        // The user server's copy names the sidecar thread it came from (D21); a copy of a copy keeps the first source.
        const copiedFrom = t.copiedFrom ?? { appId: "dev.rocketwright.app", sourceEnvironmentId: `mock-env-${env - 1}`, sourceThreadId: t.threadId, copiedAt: new Date(CLOCK0).toISOString(), sourceHistoryRevision: t.historyRevision };
        return { ...t, threadId: next, projectId: projects[p.info.projectId]!, copiedFrom };
      });
    }
    this.lecturn = { state: "connected", mode, pairing: "none" };
    this.broadcast("lecturn.status", { ...this.lecturnStatus(), switched: { environmentId: `mock-env-${env}`, projects, threadIdMap } });
    for (const p of this.projects.values()) this.broadcastEmbedThreads(p);
  }

  /** Replaces a project's Lecturn threads (as a guest-made thread or a turn would) and pushes `embed.threads`. */
  setEmbedThreads(projectId: string, threads: EmbedThread[]): void {
    const p = this.project(projectId);
    p.embedThreads = clone(threads);
    this.broadcastEmbedThreads(p);
  }

  /** The project's Lecturn threads now (a copy). */
  embedThreads(projectId: string = SEED_PROJECT_ID): EmbedThread[] {
    return clone(this.project(projectId).embedThreads);
  }

  /** The current mirror of a project (a copy). */
  snapshot(projectId: string = SEED_PROJECT_ID): ProjectSnapshot {
    return clone(this.project(projectId).snap);
  }

  /** Mirrors sidecar `resources/updated` for `uris`: one `project.patch` per subscription. */
  resourcesUpdated(projectId: string, uris: ResourceUri[]): void {
    const p = this.project(projectId);
    const keys = [...new Set(uris.flatMap(snapshotKeysFor))].sort();
    if (keys.length > 0) this.pushPatch(p, keys);
  }

  /** Plays one script step now. */
  playStep(step: ScriptStep): void {
    const p = this.project(step.projectId ?? SEED_PROJECT_ID);
    const uris = [...(step.uris ?? [])];
    if (step.commit !== undefined) {
      this.commit(p, { title: step.commit, origin: "watcher", thread: null, tool: null, toolCall: null, salt: "script" });
      uris.push(...COMMIT_URIS);
    }
    const keys = new Set(uris.flatMap(snapshotKeysFor));
    if (step.set !== undefined) {
      for (const [k, v] of Object.entries(step.set) as [SnapshotKey, JsonValue][]) {
        (p.snap as unknown as JsonObject)[k] = clone(v);
        keys.add(k);
      }
    }
    if (step.sidecar !== undefined) {
      p.snap.sidecar = { state: step.sidecar, version: step.sidecar === "ready" ? this.coreVersion : p.snap.sidecar.version };
      keys.add("sidecar");
    }
    if (keys.size > 0) this.pushPatch(p, [...keys].sort());
  }

  /** Sends an agent broker op to the project's viewport host (IF11). */
  requestBroker<O extends BrokerOp>(projectId: string, op: O, args: BrokerArgs[O], threadId: string | null): Promise<BrokerResponse<O>> {
    const requestId = `broker-${++this.counter}`;
    const host = this.hosts.get(projectId);
    if (host === undefined) {
      return Promise.resolve({ requestId, ok: false, error: { code: "no_host", message: "no viewport host registered" } });
    }
    return new Promise((resolve) => {
      const timer = this.after(this.brokerTimeoutMs, () => {
        this.broker.delete(requestId);
        resolve({ requestId, ok: false, error: { code: "timeout", message: `${op} timed out` } });
      });
      this.broker.set(requestId, (r) => {
        clearTimeout(timer);
        this.timers.delete(timer);
        this.broker.delete(requestId);
        resolve(r as BrokerResponse<O>);
      });
      const req: BrokerRequest = { requestId, projectId, threadId, op, args };
      this.push(host.conn, "broker.request", req);
    });
  }

  /** Asks the registered main socket for consent, as the agent's project tools do. */
  requestHost(request: Omit<HostRequest, "requestId">): Promise<HostResponse> {
    const conn = this.hostConn;
    if (conn === null) return Promise.reject(new Error("no host registered"));
    const requestId = `host-${++this.counter}`;
    return new Promise((resolve, reject) => {
      this.hostPending.set(requestId, { resolve, reject });
      this.push(conn, "host.request", { ...request, requestId });
    });
  }

  /** Brings a project to the front on the registered main socket. */
  showHost(show: HostShow): void {
    if (this.hostConn !== null) this.push(this.hostConn, "host.show", show);
  }

  /** The series CSV of a run, or `null` if the run is unknown. */
  seriesCsv(projectId: string, sim: string, runId: string): string | null {
    const p = this.projects.get(projectId);
    if (p === undefined) return null;
    const run = p.snap.runs.runs.find((r) => r.sim === sim && r.run_id === runId);
    if (run === undefined) return null;
    const series = this.fixtures.payload<{ series: { columns: { name: string }[]; rows: number[][] } }>("sim-result").series;
    return [series.columns.map((c) => c.name).join(","), ...series.rows.map((r) => r.join(","))].join("\n") + "\n";
  }

  /** The events JSON (`RunEvents`) of a run, or `null` if the run is unknown. */
  eventsJson(projectId: string, sim: string, runId: string): string | null {
    if (this.seriesCsv(projectId, sim, runId) === null) return null;
    const events = this.fixtures.payload<{ events?: unknown[] }>("sim-result").events ?? [];
    return JSON.stringify({ schema: "rw/1", events });
  }

  /** Stops every timer, job, and turn. */
  dispose(): void {
    this.life.abort();
    for (const t of this.timers) clearTimeout(t);
    this.timers.clear();
    for (const c of [...this.conns]) this.disconnect(c);
  }

  // ---- frames ----

  private async receive(conn: Conn, raw: string | object): Promise<void> {
    let frame: unknown = raw;
    if (typeof raw === "string") {
      try {
        frame = JSON.parse(raw);
      } catch {
        return; // no id to answer
      }
    }
    if (!isObject(frame) || frame.kind !== "request" || typeof frame.id !== "number" || !Number.isInteger(frame.id)) return;
    const id = frame.id;
    const method = frame.method;
    const deferred: (() => void)[] = [];
    try {
      if (typeof method !== "string" || !(RPC_METHODS as readonly string[]).includes(method)) {
        throw new RpcFail("invalid_params", `unknown method ${String(method)}`);
      }
      const params = frame.params ?? {};
      if (!isObject(params)) throw new RpcFail("invalid_params", "params must be an object");
      const result = await this.dispatch(conn, method as RpcMethod, params, (fn) => deferred.push(fn));
      conn.send({ kind: "response", id, ok: true, result } as ServerFrame);
    } catch (e) {
      const error: RpcError =
        e instanceof RpcFail ? { code: e.code, message: e.message } : { code: "internal", message: e instanceof Error ? e.message : String(e) };
      conn.send({ kind: "response", id, ok: false, error });
      return;
    }
    for (const fn of deferred) fn();
  }

  private dispatch(conn: Conn, method: RpcMethod, params: JsonObject, after: (fn: () => void) => void): Promise<JsonValue> | JsonValue {
    const h = this.handlers[method] as (conn: Conn, params: JsonObject, after: (fn: () => void) => void) => Promise<JsonValue> | JsonValue;
    return h.call(this, conn, params, after);
  }

  private readonly handlers: { [M in RpcMethod]: (conn: Conn, params: RpcParams<M> & JsonObject, after: (fn: () => void) => void) => RpcResult<M> | Promise<RpcResult<M>> } = {
    "project.list": () => ({ projects: [...this.projects.values()].map((p) => clone(p.info)) }),

    "project.open": (_c, params, after) => {
      const dir = str(params, "dir")!;
      const existing = [...this.projects.values()].find((p) => p.info.dir === dir);
      if (existing === undefined && inspectFolder(dir) === "folder") throw new RpcFail("not_a_project", `${dir} holds no project`);
      const p = existing ?? this.addProject(dir);
      if (existing === undefined) {
        after(() => {
          this.broadcast("project.opened", { project: clone(p.info) });
          this.broadcastEmbedThreads(p);
        });
      }
      return { project: clone(p.info) };
    },

    "project.close": (conn, params, after) => {
      const p = this.project(str(params, "projectId")!);
      for (const id of [...conn.subs]) if (this.subs.get(id)?.projectId === p.info.projectId) this.dropSub(id);
      // As the app server: the project closes once no window holds a subscription.
      if (![...this.subs.values()].some((s) => s.projectId === p.info.projectId)) {
        for (const job of p.jobs.values()) job.ctl.abort();
        this.projects.delete(p.info.projectId);
        this.hosts.delete(p.info.projectId);
        this.hostContexts.delete(p.info.projectId);
        after(() => this.broadcast("project.closed", { projectId: p.info.projectId }));
      }
      return {};
    },

    "project.create": (_c, params, after) => {
      const base = str(params, "name")!;
      const location = str(params, "location", true) ?? MOCK_DEFAULT_LOCATION;
      const template = params.template;
      if (template !== undefined && !(PROJECT_TEMPLATES as readonly unknown[]).includes(template)) throw new RpcFail("invalid_params", "template: unknown");
      if (base.includes("/")) throw new RpcFail("invalid_params", "name: one folder name, no separators");
      const taken = (name: string): boolean => [...this.projects.values()].some((p) => p.info.dir === `${location}/${name}`);
      let name = base;
      // The sample is reopened by creating it again, so its name dedupes (U14); anything else refuses.
      if (template === "sample") for (let n = 2; taken(name); n++) name = `${base} ${n}`;
      if (taken(name)) throw new RpcFail("conflict", `${location}/${name} already holds a project`);
      const p = this.addProject(`${location}/${name}`);
      after(() => {
        this.broadcast("project.opened", { project: clone(p.info) });
        this.broadcastEmbedThreads(p);
      });
      return { project: clone(p.info) };
    },

    "project.inspect": (_c, params) => {
      const dir = str(params, "dir")!;
      const open = [...this.projects.values()].find((p) => p.info.dir === dir);
      if (open !== undefined) return { dir, state: "project", name: open.info.name, collisions: [] };
      const state = inspectFolder(dir);
      return { dir, state, name: null, collisions: state === "folder" ? ["rocket.rw.toml"] : [] };
    },

    "project.defaults": () => ({ location: MOCK_DEFAULT_LOCATION }),

    "project.rename": (_c, params, after) => {
      const p = this.project(str(params, "projectId")!);
      p.info.name = str(params, "name")!;
      after(() => this.broadcast("project.updated", { project: clone(p.info) }));
      return { project: clone(p.info) };
    },

    "project.restartSidecar": (_c, params, after) => {
      const p = this.project(str(params, "projectId")!);
      after(() => {
        this.playStep({ afterMs: 0, projectId: p.info.projectId, sidecar: "restarting" });
        this.playStep({ afterMs: 0, projectId: p.info.projectId, sidecar: "ready" });
      });
      return {};
    },

    "project.subscribe": (conn, params, after) => {
      const p = this.project(str(params, "projectId")!);
      const subscriptionId = this.addSub({ conn, projectId: p.info.projectId, kind: "project" });
      after(() => {
        this.push(conn, "project.snapshot", { subscriptionId, snapshot: clone(p.snap) });
        this.startScript(p);
      });
      return { subscriptionId, snapshot: clone(p.snap) };
    },

    "project.unsubscribe": (conn, params) => {
      const id = str(params, "subscriptionId")!;
      if (!conn.subs.has(id)) throw new RpcFail("not_found", `no subscription ${id}`);
      this.dropSub(id);
      return {};
    },

    "model.patch": (_c, params, after) => {
      const p = this.project(str(params, "projectId")!);
      const ops = params.ops;
      if (!Array.isArray(ops) || ops.length === 0 || !ops.every((o) => isObject(o) && typeof o.op === "string" && typeof o.path === "string")) {
        throw new RpcFail("invalid_params", "ops: expected a non-empty array of patch ops");
      }
      const label = str(params, "label", true) ?? `Patch ${ops.map((o) => (o as JsonObject).path).join(", ")}`;
      const salt = JSON.stringify(ops);
      if (bool(params, "dry_run")) {
        const preview = this.dryRun(p, "tools/model_patch.output", salt);
        // The check as it would be: here, as it is, with what the delta says is new.
        if (bool(params, "solids")) {
          preview.solids = clone(p.snap.check?.solids ?? { state: "unavailable" });
          preview.diagnostics = clone([...(p.snap.check?.diagnostics ?? []), ...preview.delta.new_diagnostics]);
        }
        return preview;
      }
      const out = this.commit(p, { title: label, origin: "ui", thread: "ui", tool: "model_patch", toolCall: null, salt });
      after(() => this.resourcesUpdated(p.info.projectId, COMMIT_URIS));
      return out;
    },

    "check.run": (_c, params) => {
      const p = this.project(str(params, "projectId")!);
      str(params, "config", true);
      bool(params, "strict");
      if (p.snap.check === null) throw new RpcFail("sidecar_unavailable", "no check report yet");
      return clone(p.snap.check);
    },

    "sim.run": (_c, params, after) => this.simRun(this.project(str(params, "projectId")!), str(params, "sim")!, bool(params, "force"), after),

    "job.cancel": (_c, params, after) => {
      const p = this.project(str(params, "projectId")!);
      const jobId = str(params, "jobId")!;
      const job = p.snap.jobs.find((j) => j.job_id === jobId);
      if (job === undefined) throw new RpcFail("not_found", `no job ${jobId}`);
      const st = p.jobs.get(jobId);
      if (st !== undefined && (job.state === "queued" || job.state === "running")) {
        st.ctl.abort();
        p.jobs.delete(jobId);
        job.state = "cancelled";
        this.restoreRun(p, String(job.sim), st.prevRun);
        after(() => this.resourcesUpdated(p.info.projectId, [`rw://jobs/${jobId}`, "rw://runs/index"]));
      }
      return clone(job);
    },

    "model.get": (_c, params) => {
      const p = this.project(str(params, "projectId")!);
      const version = str(params, "version");
      if (version !== undefined && version !== "live") this.resolveVersion(p, version);
      const model = this.fixtures.payload<EvaluatedModel>("evaluated-model");
      const out: ModelGetOut = { model_hash: model.model_hash, path: "", model };
      return out;
    },

    "history.compare": (_c, params) => {
      const p = this.project(str(params, "projectId")!);
      const a = str(params, "a")!;
      const b = str(params, "b")!;
      this.resolveVersion(p, a);
      this.resolveVersion(p, b);
      const out = this.fixtures.payload<CompareOut>("tools/history_compare.output");
      out.a = a;
      out.b = b;
      out.model.a = a;
      out.model.b = b;
      return out;
    },

    "history.tag": (_c, params, after) => {
      const p = this.project(str(params, "projectId")!);
      const name = str(params, "name")!;
      const version = str(params, "version", true);
      const seq = version === undefined ? p.seq : this.resolveVersion(p, version);
      const step = p.snap.history.steps.find((s) => s.seq === seq);
      const rev = this.fixtures.payload<Revision>("tools/history_tag.output");
      rev.number = Math.max(0, ...p.snap.history.revisions.map((r) => Number(r.number))) + 1;
      rev.name = name;
      rev.step = seq;
      rev.id = step === undefined ? sha1(`step:${seq}`) : String(step.id);
      p.snap.history.revisions.push(clone(rev));
      if (step !== undefined) step.rev = `rev:${String(rev.number).padStart(2, "0")}`;
      after(() => this.resourcesUpdated(p.info.projectId, ["rw://project/history"]));
      return rev;
    },

    "history.restore": (_c, params, after) => {
      const p = this.project(str(params, "projectId")!);
      const version = str(params, "version")!;
      this.resolveVersion(p, version);
      if (bool(params, "dry_run")) return this.dryRun(p, "tools/history_restore.output", `restore ${version}`);
      const out = this.commit(p, { title: `Restore ${version}`, origin: "ui", thread: "ui", tool: "history_restore", toolCall: null, salt: version, base: "tools/history_restore.output" });
      after(() => this.resourcesUpdated(p.info.projectId, COMMIT_URIS));
      return out;
    },

    "library.search": (_c, params) => {
      this.project(str(params, "projectId")!);
      return this.fixtures.payload<LibrarySearchOut>("tools/library_search.output");
    },

    // M3.6: the mock keeps thumbnails in memory per (model_hash, id).
    "thumb.get": (_c, params) => {
      this.project(str(params, "projectId")!);
      const hash = str(params, "model_hash")!;
      const thumbs: Record<string, string> = {};
      for (const [k, v] of this.thumbs) if (k.startsWith(`${hash}/`)) thumbs[k.slice(hash.length + 1)] = v;
      return { thumbs };
    },

    "thumb.put": (_c, params) => {
      this.project(str(params, "projectId")!);
      this.thumbs.set(`${str(params, "model_hash")!}/${str(params, "id")!}`, str(params, "png_base64")!);
      return {};
    },

    "engine.design": (_c, params) => {
      this.project(str(params, "projectId")!);
      return { ...this.fixtures.payload<EngineDesignOut>("tools/engine_design.output"), engine: str(params, "engine")! };
    },

    "engine.simulate": (_c, params) => {
      this.project(str(params, "projectId")!);
      str(params, "engine");
      return this.fixtures.payload<SimulateOut>("tools/engine_simulate.output");
    },

    "cfd.import": (_c, params) => {
      this.project(str(params, "projectId")!);
      str(params, "path");
      return this.fixtures.payload<CfdImportOut>("tools/cfd_import.output");
    },

    "cfd.list": (_c, params) => {
      this.project(str(params, "projectId")!);
      return { datasets: [this.fixtures.payload<CfdImportOut>("tools/cfd_import.output").dataset] };
    },

    "motor.thrustcurveSearch": (_c, params) => {
      this.project(str(params, "projectId")!);
      return this.fixtures.payload<ThrustcurveSearchOut>("tools/thrustcurve_search.output");
    },

    "motor.thrustcurveFetch": (_c, params) => {
      this.project(str(params, "projectId")!);
      str(params, "motor");
      return this.fixtures.payload<ThrustcurveFetchOut>("tools/thrustcurve_fetch.output");
    },

    "component.remove": (_c, params, after) => {
      const p = this.project(str(params, "projectId")!);
      const id = str(params, "id")!;
      if (bool(params, "dry_run")) return this.dryRun(p, "tools/component_remove.output", `remove ${id}`);
      const out = this.commit(p, { title: str(params, "label", true) ?? `Remove ${id}`, origin: "ui", thread: "ui", tool: "component_remove", toolCall: null, salt: `remove ${id}`, base: "tools/component_remove.output" });
      after(() => this.resourcesUpdated(p.info.projectId, COMMIT_URIS));
      return out;
    },

    "part.list": (_c, params) => {
      this.project(str(params, "projectId")!);
      return this.fixtures.payload<PartListOut>("tools/part_list.output");
    },

    "part.get": (_c, params) => {
      this.project(str(params, "projectId")!);
      return this.fixtures.payload<PartGetOut>("tools/part_get.output");
    },

    // The recorded answer to one edit, whatever is asked: the tests of the page script their own.
    "part.edit": (_c, params) => {
      this.project(str(params, "projectId")!);
      if (!Array.isArray(params.ops) || params.ops.length === 0) throw new RpcFail("invalid_params", "ops: expected a non-empty array");
      return this.fixtures.payload<PartEditOut>("tools/part_edit.output");
    },

    "part.measure": (_c, params) => {
      this.project(str(params, "projectId")!);
      return this.fixtures.payload<PartMeasureOut>("tools/part_measure.output");
    },

    "part.names": (_c, params) => {
      this.project(str(params, "projectId")!);
      return this.fixtures.payload<PartNamesOut>("tools/part_names.output");
    },

    "component.faces": (_c, params): ComponentFacesOut => {
      this.project(str(params, "projectId")!);
      return { component: str(params, "component")!, faces: [], measured: [], note: "there is no mesh to pick on: this is a mock" };
    },

    // The fore end of a tube, across it.
    "component.outlines": (_c, params): ComponentOutlinesOut => {
      this.project(str(params, "projectId")!);
      const component = str(params, "component")!;
      const rim = (name: string, label: string, radius: number) => ({ kind: "edge", name, label, at_mm: [0, -radius, 0] as [number, number, number], curves: [{ type: "circle" as const, center: [0, 0] as [number, number], radius, ccw: true }] });
      return {
        component,
        part: str(params, "part")!,
        feature: str(params, "feature", true) ?? "f900",
        frame: { origin_mm: [0, 0, 0], x: [0, 1, 0], y: [0, 0, 1], normal: [1, 0, 0] },
        rocket: { origin_mm: [0, 0, 0], x: [1, 0, 0], z: [0, 0, 1] },
        outlines: [rim("fore|outer", "the front edge outside", 14.5), rim("bore|fore", "the front edge of the bore", 14.1)],
      };
    },

    "part.importBody": (_c, params) => {
      this.project(str(params, "projectId")!);
      str(params, "path");
      const out = this.fixtures.payload<PartImportBodyOut>("tools/part_import_body.output");
      return { ...out, dry_run: bool(params, "dry_run") };
    },

    // An empty sketch: the tests of the page script their own.
    "part.sketch": (_c, params): PartSketchOut => {
      this.project(str(params, "projectId")!);
      const sketch = isObject(params.sketch) ? params.sketch : undefined;
      // A frame of a drag against a sketch named by an earlier answer.
      if (params.drawing != null) return { part: str(params, "part")!, feature: "f900", solved: { status: "full", freedom: 0, points: { origin: [0, 0] } } };
      const feature = str(params, "feature", true) ?? "f900";
      if (params.feature == null && sketch === undefined) throw new RpcFail("invalid_params", "feature: a sketch of the part, or all of a new one in `sketch`");
      const frame = { origin_mm: [0, 0, 0] as [number, number, number], x: [1, 0, 0] as [number, number, number], y: [0, 1, 0] as [number, number, number], normal: [0, 0, 1] as [number, number, number] };
      const out: PartSketchOut = { part: str(params, "part")!, feature, solved: { status: "full", freedom: 0, points: { origin: [0, 0] } }, frame };
      if (!isObject(params.tool)) out.drawing = "0123456789abcdef01234567";
      else out.change = { feature, status: "full", freedom: 0, added: [], removed: [], notes: [], sketch: sketch ?? {} };
      return out;
    },

    "part.help": (_c, params) => {
      this.project(str(params, "projectId")!);
      return this.fixtures.payload<PartHelpOut>("tools/part_help.output");
    },

    "part.draft": (_c, params) => {
      this.project(str(params, "projectId")!);
      return {};
    },

    "snapshot.list": (_c, params) => {
      this.project(str(params, "projectId")!);
      return { snapshots: [{ id: "s1", ts: "2026-08-01T12:00:00Z", thread: "t1", step: 3 }] };
    },

    "snapshot.restore": (_c, params, after) => {
      const p = this.project(str(params, "projectId")!);
      const id = str(params, "id")!;
      if (id !== "s1") throw new RpcFail("api_error", `there is no snapshot ${id}`);
      if (bool(params, "dry_run")) return this.dryRun(p, "tools/history_restore.output", `restore snapshot ${id}`);
      const out = this.commit(p, { title: `Restore snapshot ${id}`, origin: "ui", thread: "ui", tool: "snapshot_restore", toolCall: null, salt: `snapshot ${id}`, base: "tools/history_restore.output", copiedAfter: 3 });
      after(() => this.resourcesUpdated(p.info.projectId, COMMIT_URIS));
      return out;
    },

    "import.file": (_c, params, after) => {
      const p = this.project(str(params, "projectId")!);
      const path = str(params, "path")!;
      if (params.kind !== "ork" && params.kind !== "motor") throw new RpcFail("invalid_params", "kind: expected ork|motor");
      if (bool(params, "dry_run")) return this.dryRun(p, "tools/import_file.output", `import ${path}`) as ImportOut;
      const out = this.commit(p, { title: `Import ${basename(path)}`, origin: "ui", thread: "ui", tool: "import_file", toolCall: null, salt: `import ${path}`, base: "tools/import_file.output" }) as ImportOut;
      after(() => this.resourcesUpdated(p.info.projectId, COMMIT_URIS));
      return out;
    },

    "export.file": (_c, params) => {
      this.project(str(params, "projectId")!);
      // Only a dry run may leave the path out; it writes nothing and names the file it would write.
      const dryRun = bool(params, "dry_run");
      const path = str(params, "path", dryRun);
      str(params, "format");
      if (bool(params, "allow_outside")) throw new RpcFail("forbidden", "allow_outside: not on this socket");
      const out = this.fixtures.payload<ExportOut>("tools/export_file.output");
      return { ...out, path: path ?? basename(out.path), ...(dryRun ? { dry_run: true } : {}) };
    },

    // A small valid preview: a 20 x 20 x 10 mm block on the bed named after the first component, or a 1:1 outline for a flat format.
    "export.preview": (_c, params) => {
      this.project(str(params, "projectId")!);
      const format = str(params, "format")!;
      const components = Array.isArray(params.components) ? params.components.filter((c): c is string => typeof c === "string" && c !== "") : [];
      if (format === "dxf" || format === "svg") return { solids: [], svg: MOCK_PREVIEW_SVG, coarsened: false };
      return { solids: [encodePreviewSolid(components[0] ?? "part", MOCK_BLOCK.positions, MOCK_BLOCK.indices)], svg: null, coarsened: false };
    },

    render: (_c, params) => {
      this.project(str(params, "projectId")!);
      str(params, "view");
      return this.fixtures.payload<RenderResult>("tools/render.output");
    },

    "motor.search": (_c, params) => {
      this.project(str(params, "projectId")!);
      return this.fixtures.payload<MotorSearchOut>("tools/motor_search.output");
    },

    "motor.show": (_c, params) => {
      this.project(str(params, "projectId")!);
      const info = this.fixtures.payload<MotorSearchOut>("tools/motor_search.output").motors[0]!;
      return { info: { ...info, id: str(params, "id")! }, curve: this.fixtures.payload<ThrustCurve>("thrust-curve") };
    },

    "run.delete": (_c, params, after) => {
      const p = this.project(str(params, "projectId")!);
      const run = str(params, "run")!;
      const runId = run.split("/").at(-1);
      const idx = p.snap.runs.runs.findIndex((r) => r.run_id === runId);
      if (idx < 0) throw new RpcFail("not_found", `no run ${run}`);
      const out = this.dryRun(p, "tools/model_patch.output", `delete ${run}`);
      out.model_hash = p.snap.files.model_hash;
      // Nothing about the model changes (U43): an empty delta.
      Object.assign(out.delta, { model_hash: p.snap.files.model_hash, changed: {}, new_diagnostics: [], resolved_diagnostics: [] });
      if (bool(params, "dry_run")) return out;
      out.dry_run = false;
      p.snap.runs.runs.splice(idx, 1);
      after(() => this.resourcesUpdated(p.info.projectId, ["rw://runs/index"]));
      return out;
    },

    "broker.hostRegister": (conn, params) => {
      const p = this.project(str(params, "projectId")!);
      const hostId = str(params, "hostId")!;
      const caps = params.capabilities;
      if (!isObject(caps) || !Array.isArray(caps.ops) || (caps.backend !== "webgpu" && caps.backend !== "webgl2")) {
        throw new RpcFail("invalid_params", "capabilities: expected {ops, backend}");
      }
      this.hosts.set(p.info.projectId, { conn, hostId, capabilities: caps as unknown as BrokerCapabilities });
      return {};
    },

    "broker.respond": (_c, params) => {
      const requestId = str(params, "requestId")!;
      const done = this.broker.get(requestId);
      if (done === undefined) throw new RpcFail("not_found", `no pending broker request ${requestId}`);
      if (typeof params.ok !== "boolean") throw new RpcFail("invalid_params", "ok: expected a boolean");
      done(params as unknown as BrokerResponse);
      return {};
    },

    // A fake target: nothing serves it.
    "embed.target": (_c, params) => this.embedTarget(this.project(str(params, "projectId")!), str(params, "threadId", true)),

    "embed.refreshToken": (_c, params) => this.embedTarget(this.project(str(params, "projectId")!), undefined),

    "embed.setThreadAppData": (_c, params, after) => {
      const p = this.project(str(params, "projectId")!);
      const threadId = str(params, "threadId")!;
      const t = p.embedThreads.find((x) => x.threadId === threadId);
      if (t === undefined) throw new RpcFail("not_found", `no Lecturn thread ${threadId}`);
      const appData = params.appData;
      if (appData !== null && typeof appData !== "string") throw new RpcFail("invalid_params", "appData: expected a string or null");
      if (typeof appData === "string" && Buffer.byteLength(appData) > 1024) throw new RpcFail("invalid_params", "appData: at most 1024 bytes");
      const subtitle = params.subtitle;
      if (subtitle !== undefined && subtitle !== null && (typeof subtitle !== "string" || subtitle.length > 80)) {
        throw new RpcFail("invalid_params", "subtitle: expected a string of at most 80 characters, or null");
      }
      t.appData = appData;
      if (subtitle !== undefined) t.subtitle = subtitle;
      after(() => this.broadcastEmbedThreads(p));
      return {};
    },

    "embed.createThread": (_c, params, after) => {
      const p = this.project(str(params, "projectId")!);
      const title = str(params, "title")!;
      const appData = params.appData;
      if (typeof appData !== "string" || Buffer.byteLength(appData) > 1024) throw new RpcFail("invalid_params", "appData: expected a string of at most 1024 bytes");
      const at = new Date(CLOCK0).toISOString();
      const threadId = `lt-${this.lecturnEnv}-${p.info.projectId}-${++this.counter}`;
      p.embedThreads = [{ threadId, projectId: `lp-${this.lecturnEnv}-${p.info.projectId}`, workspaceRoot: p.info.dir, title, createdAt: at, updatedAt: at, historyRevision: 0, state: "idle", appData, subtitle: null }, ...p.embedThreads];
      after(() => this.broadcastEmbedThreads(p));
      return { threadId };
    },

    "embed.setHostContext": (_c, params) => {
      const p = this.project(str(params, "projectId")!);
      const text = params.text;
      if (typeof text !== "string") throw new RpcFail("invalid_params", "text: expected a string");
      if (Buffer.byteLength(text) > 4096) throw new RpcFail("invalid_params", "text: at most 4096 bytes");
      this.hostContexts.set(p.info.projectId, text);
      return { applied: true };
    },

    "host.register": (conn, params) => {
      str(params, "token");
      if (this.hostConn !== null && this.hostConn !== conn) throw new RpcFail("forbidden", "the host channel is already registered");
      this.hostConn = conn;
      return {};
    },

    "host.respond": (conn, params) => {
      if (conn !== this.hostConn) throw new RpcFail("forbidden", "host.respond: not the registered host");
      const requestId = str(params, "requestId")!;
      if (typeof params.accepted !== "boolean") throw new RpcFail("invalid_params", "accepted: expected a boolean");
      const pending = this.hostPending.get(requestId);
      if (pending === undefined) throw new RpcFail("not_found", `no pending host request ${requestId}`);
      this.hostPending.delete(requestId);
      pending.resolve(params as unknown as HostResponse);
      return {};
    },

    "test.call": async (_c, params) => {
      if (!this.testHooks) throw new RpcFail("hooks_disabled", "test hooks need RW_TEST_HOOKS=1");
      const p = this.project(str(params, "projectId")!);
      const op = params.op;
      if (typeof op !== "string" || !(TEST_HOOK_OPS as readonly string[]).includes(op)) throw new RpcFail("invalid_params", `op: not a test hook`);
      if (!isObject(params.args)) throw new RpcFail("invalid_params", "args: expected an object");
      const r = await this.requestBroker(p.info.projectId, op as BrokerOp, params.args as never, null);
      if (!r.ok) throw new RpcFail(r.error.code === "no_host" ? "not_found" : "internal", `${r.error.code}: ${r.error.message}`);
      return r.result as JsonObject;
    },
  };

  // ---- projects, subscriptions, pushes ----

  private addProject(dir: string, id?: string): ProjectState {
    const base = id ?? (basename(dir).toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "project");
    let projectId = base;
    for (let n = 2; this.projects.has(projectId); n++) projectId = `${base}-${n}`;
    const f = this.fixtures;
    const history = f.payload<HistoryListOut>("tools/history_list.output");
    const info: ProjectInfo = { projectId, dir, name: id === SEED_PROJECT_ID ? "Research vehicle" : basename(dir) };
    const snap: ProjectSnapshot = {
      project: info,
      sidecar: { state: "ready", version: this.coreVersion },
      evaluated: f.payload<EvaluatedModel>("evaluated-model"),
      check: f.payload<CheckReport>("check-report"),
      files: f.payload<ProjectFiles>("project-files"),
      history,
      runs: f.payload<RunListOut>("tools/run_list.output"),
      jobs: [],
    };
    const p: ProjectState = { info, snap, seq: Math.max(0, ...history.steps.map((s) => s.seq)), jobs: new Map(), scripted: false, embedThreads: [] };
    p.embedThreads = [this.seedEmbedThread(p)];
    this.projects.set(projectId, p);
    return p;
  }

  private project(projectId: string): ProjectState {
    const p = this.projects.get(projectId);
    if (p === undefined) throw new RpcFail("not_found", `no project ${projectId}`);
    return p;
  }

  private addSub(sub: Sub): string {
    const id = `sub-${++this.counter}`;
    this.subs.set(id, sub);
    sub.conn.subs.add(id);
    return id;
  }

  private dropSub(id: string): void {
    this.subs.get(id)?.conn.subs.delete(id);
    this.subs.delete(id);
  }

  private disconnect(conn: Conn): void {
    if (!this.conns.delete(conn)) return;
    for (const id of [...conn.subs]) this.dropSub(id);
    for (const [pid, h] of this.hosts) if (h.conn === conn) this.hosts.delete(pid);
    if (this.hostConn === conn) {
      this.hostConn = null;
      for (const pending of this.hostPending.values()) pending.reject(new Error("the host disconnected"));
      this.hostPending.clear();
    }
  }

  private push<T extends RpcTopic>(conn: Conn, topic: T, payload: RpcTopics[T]): void {
    if (this.conns.has(conn)) conn.send({ kind: "push", topic, payload: clone(payload) } as ServerFrame);
  }

  private pushPatch(p: ProjectState, keys: SnapshotKey[]): void {
    const patch: ProjectPatch = { projectId: p.info.projectId };
    for (const k of keys) (patch as unknown as JsonObject)[k] = p.snap[k] as unknown as JsonValue;
    for (const [subscriptionId, s] of this.subs) {
      if (s.kind === "project" && s.projectId === p.info.projectId) this.push(s.conn, "project.patch", { subscriptionId, patch });
    }
  }

  private broadcast<T extends RpcTopic>(topic: T, payload: RpcTopics[T]): void {
    for (const c of this.conns) this.push(c, topic, payload);
  }

  private lecturnStatus(): LecturnStatus {
    return clone(this.lecturn);
  }

  private embedTarget(p: ProjectState, threadId: string | undefined): EmbedTarget {
    const path = [`lp-${this.lecturnEnv}-${p.info.projectId}`, ...(threadId === undefined ? [] : [threadId])].map(encodeURIComponent).join("/");
    return { url: `http://127.0.0.1:1/embed/mock-env-${this.lecturnEnv}/${path}`, token: `mock-embed-token-${++this.counter}`, expiresAt: new Date(this.now() + 300_000).toISOString() };
  }

  /** One idle Lecturn thread bound to page 01, so the rail has a row. */
  private seedEmbedThread(p: ProjectState): EmbedThread {
    const at = new Date(CLOCK0).toISOString();
    return {
      threadId: `lt-${this.lecturnEnv}-${p.info.projectId}-1`,
      projectId: `lp-${this.lecturnEnv}-${p.info.projectId}`,
      workspaceRoot: p.info.dir,
      title: "Assembly review",
      createdAt: at,
      updatedAt: at,
      historyRevision: 8,
      state: "idle",
      appData: JSON.stringify({ page: "assembly" }),
      subtitle: null,
    };
  }

  private broadcastEmbedThreads(p: ProjectState): void {
    this.broadcast("embed.threads", { projectId: p.info.projectId, threads: p.embedThreads });
  }

  private startScript(p: ProjectState): void {
    if (p.scripted) return;
    p.scripted = true;
    for (const step of this.script) {
      if ((step.projectId ?? SEED_PROJECT_ID) === p.info.projectId) {
        this.after(step.afterMs, () => {
          if (this.projects.has(p.info.projectId)) this.playStep(step);
        });
      }
    }
  }

  // ---- model changes ----

  private resolveVersion(p: ProjectState, v: string): number {
    if (v === "HEAD") return p.seq;
    let m = /^step:(\d+)$/.exec(v);
    if (m !== null && Number(m[1]) >= 1 && Number(m[1]) <= p.seq) return Number(m[1]);
    m = /^rev:(\d+)$/.exec(v);
    const rev = p.snap.history.revisions.find((r) => (m !== null && Number(r.number) === Number(m[1])) || r.name === v || r.id === v);
    if (rev !== undefined) return Number(rev.step);
    const step = p.snap.history.steps.find((s) => s.id === v);
    if (step !== undefined) return step.seq;
    throw new RpcFail("not_found", `no version ${v}`);
  }

  private dryRun(p: ProjectState, base: string, salt: string): MutationOut {
    const out = this.fixtures.payload<MutationOut & { files: JsonValue[] }>(base);
    const hash = sha256(`${p.snap.files.model_hash}|dry|${salt}`);
    out.dry_run = true;
    out.model_hash = hash;
    out.files = [];
    delete out.step;
    out.delta.model_hash = hash;
    delete out.delta.step;
    return out;
  }

  /** Records a new step (the sidecar's write) and updates the mirror; the caller pushes COMMIT_URIS. */
  private commit(
    p: ProjectState,
    c: { title: string; origin: Origin; thread: string | null; tool: string | null; toolCall: string | null; salt: string; base?: string; copiedAfter?: number },
  ): MutationOut {
    const prev = p.snap.history.steps.find((s) => s.seq === p.seq);
    const seq = ++p.seq;
    const hash = sha256(`${p.snap.files.model_hash}|${seq}|${c.salt}`);
    const step = this.fixtures.payload<HistoryStep>("history-step");
    step.seq = seq;
    step.id = sha1(`${p.info.projectId}|${hash}`);
    if (prev !== undefined) step.prev = String(prev.id);
    else delete step.prev;
    step.ts = new Date(CLOCK0 + seq * 60_000).toISOString().replace(".000Z", "Z");
    step.origin = c.origin;
    step.title = c.title;
    step.model_hash = hash;
    for (const [k, v] of [["thread", c.thread], ["tool", c.tool], ["tool_call", c.toolCall]] as const) {
      if (v === null) delete step[k];
      else step[k] = v;
    }
    if (c.copiedAfter !== undefined) step.copied_after = c.copiedAfter;
    delete step.rev;
    p.snap.history.steps.push(step);

    if (p.snap.evaluated !== null) p.snap.evaluated.model_hash = hash;
    if (p.snap.check !== null) p.snap.check.model_hash = hash;
    p.snap.files.model_hash = hash;
    this.setRunsHash(p, hash);

    const out = this.fixtures.payload<MutationOut>(c.base ?? "tools/model_patch.output");
    out.dry_run = false;
    out.step = `step:${seq}`;
    out.model_hash = hash;
    out.files = [{ path: "rocket.rw.toml", status: "M" }];
    out.delta.model_hash = hash;
    out.delta.step = `step:${seq}`;
    return out;
  }

  /** Run status is computed from the model hash (I7). */
  private setRunsHash(p: ProjectState, hash: string): void {
    p.snap.runs.model_hash = hash;
    for (const r of p.snap.runs.runs) {
      if (r.status === "complete" || r.status === "outdated") r.status = r.model_hash === hash ? "complete" : "outdated";
    }
  }

  // ---- jobs ----

  private simRun(p: ProjectState, sim: string, force: boolean, after: (fn: () => void) => void): SimulateOut {
    const hash = p.snap.files.model_hash;
    const runs = p.snap.runs.runs;
    const idx = runs.findIndex((r) => r.sim === sim);
    const entry = runs[idx];
    const out = this.fixtures.payload<SimulateOut>("tools/simulate.output");
    out.sim = sim;
    if (entry !== undefined && entry.status === "complete" && entry.model_hash === hash && !force) {
      out.run_id = String(entry.run_id);
      out.status = "complete";
      out.cached = true;
      delete out.job_id;
      return out;
    }
    const jobId = `job-${String(++this.jobSeq).padStart(4, "0")}`;
    const runId = sha256(`${sim}|${hash}|${jobId}`).slice(0, 12);
    out.run_id = runId;
    out.status = "running";
    out.cached = false;
    out.job_id = jobId;

    const job = this.fixtures.payload<JobInfo>("job-info");
    Object.assign(job, { job_id: jobId, kind: "simulate", state: "queued", progress: 0, sim, run_id: runId });
    p.snap.jobs.push(job);
    const ctl = new AbortController();
    p.jobs.set(jobId, { ctl, prevRun: entry === undefined ? null : clone(entry) });
    const run: RunListEntry = entry ?? ({ ...clone(runs[0] ?? {}), sim, sim_name: sim } as RunListEntry);
    Object.assign(run, { status: "running", run_id: runId, model_hash: hash });
    if (entry === undefined) runs.push(run);
    const uris: ResourceUri[] = [`rw://jobs/${jobId}`, "rw://runs/index"];

    after(() => {
      this.resourcesUpdated(p.info.projectId, uris);
      void (async () => {
        try {
          await this.sleep(this.tickMs, ctl.signal);
          job.state = "running";
          job.progress = 0.5;
          this.resourcesUpdated(p.info.projectId, [`rw://jobs/${jobId}`]);
          await this.sleep(this.tickMs, ctl.signal);
          job.state = "complete";
          job.progress = 1;
          p.jobs.delete(jobId);
          const current = runs.find((r) => r.sim === sim);
          if (current !== undefined) {
            current.summary = this.fixtures.payload("run-summary");
            current.status = current.model_hash === p.snap.files.model_hash ? "complete" : "outdated";
          }
          this.resourcesUpdated(p.info.projectId, [...uris, `rw://runs/${runId}/summary`]);
        } catch (e) {
          if (!(e instanceof Aborted)) throw e;
        }
      })();
    });
    return out;
  }

  private restoreRun(p: ProjectState, sim: string, prev: RunListEntry | null): void {
    const runs = p.snap.runs.runs;
    const idx = runs.findIndex((r) => r.sim === sim);
    if (idx < 0) return;
    if (prev === null) runs.splice(idx, 1);
    else runs[idx] = prev;
    this.setRunsHash(p, p.snap.files.model_hash);
  }

  // ---- time ----

  private now(): number {
    return CLOCK0 + ++this.clock * 1000;
  }

  private after(ms: number, fn: () => void): ReturnType<typeof setTimeout> {
    const t = setTimeout(() => {
      this.timers.delete(t);
      fn();
    }, ms);
    this.timers.add(t);
    return t;
  }

  private sleep(ms: number, signal: AbortSignal): Promise<void> {
    return new Promise((resolve, reject) => {
      if (signal.aborted) return reject(new Aborted());
      const onAbort = (): void => {
        clearTimeout(t);
        this.timers.delete(t);
        reject(new Aborted());
      };
      const t = this.after(ms, () => {
        signal.removeEventListener("abort", onAbort);
        resolve();
      });
      signal.addEventListener("abort", onAbort, { once: true });
    });
  }
}

// ---- HTTP + WebSocket transport ---------------------------------------------------

export interface MockServer {
  /** `ws://127.0.0.1:<port>/rpc` */
  url: string;
  /** `http://127.0.0.1:<port>` (series CSV). */
  httpUrl: string;
  port: number;
  mock: MockRpc;
  close(): Promise<void>;
}

const SERIES_RE = /^\/api\/projects\/([^/]+)\/runs\/([^/]+)\/([^/]+)\/series\.csv$/;
const EVENTS_RE = /^\/api\/projects\/([^/]+)\/runs\/([^/]+)\/([^/]+)\/events\.json$/;

/** Starts the mock on 127.0.0.1 (`port` 0 = any free port). */
export async function startMockServer(opts: MockOptions & { port?: number; host?: string } = {}): Promise<MockServer> {
  const mock = new MockRpc(opts);
  const host = opts.host ?? "127.0.0.1";
  const server: Server = createServer((req: IncomingMessage, res: ServerResponse) => {
    const path = new URL(req.url ?? "/", "http://localhost").pathname;
    const m = SERIES_RE.exec(path);
    if (req.method === "GET" && m !== null) {
      const csv = mock.seriesCsv(decodeURIComponent(m[1]!), decodeURIComponent(m[2]!), decodeURIComponent(m[3]!));
      if (csv !== null) {
        res.writeHead(200, { "content-type": "text/csv; charset=utf-8", "access-control-allow-origin": "*" });
        res.end(csv);
        return;
      }
    }
    const e = EVENTS_RE.exec(path);
    if (req.method === "GET" && e !== null) {
      const json = mock.eventsJson(decodeURIComponent(e[1]!), decodeURIComponent(e[2]!), decodeURIComponent(e[3]!));
      if (json !== null) {
        res.writeHead(200, { "content-type": "application/json", "access-control-allow-origin": "*" });
        res.end(json);
        return;
      }
    }
    if (req.method === "GET" && path === "/healthz") {
      res.writeHead(200, { "content-type": "text/plain" });
      res.end("ok\n");
      return;
    }
    res.writeHead(404, { "content-type": "text/plain" });
    res.end("not found\n");
  });
  server.on("upgrade", (req, socket) => {
    const path = new URL(req.url ?? "/", "http://localhost").pathname;
    if (path !== RPC_PATH) {
      socket.end("HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n");
      return;
    }
    acceptUpgrade(req, socket, (ws) => {
      const client = mock.connect((frame) => ws.send(JSON.stringify(frame)));
      return { message: (text) => client.receive(text), close: () => client.close() };
    });
  });
  await new Promise<void>((resolve, reject) => {
    server.once("error", reject);
    server.listen(opts.port ?? 0, host, () => resolve());
  });
  const port = (server.address() as AddressInfo).port;
  return {
    url: `ws://${host}:${port}${RPC_PATH}`,
    httpUrl: `http://${host}:${port}`,
    port,
    mock,
    close: () =>
      new Promise<void>((resolve) => {
        mock.dispose();
        server.closeAllConnections();
        server.close(() => resolve());
      }),
  };
}

// ---- CLI ----------------------------------------------------------------------------

async function main(argv: string[]): Promise<void> {
  const arg = (name: string): string | undefined => {
    const i = argv.indexOf(name);
    return i >= 0 ? argv[i + 1] : undefined;
  };
  const script: ScriptStep[] = [];
  if (argv.includes("--demo")) script.push(...DEMO_SCRIPT);
  const scriptFile = arg("--script");
  if (scriptFile !== undefined) script.push(...(JSON.parse(readFileSync(scriptFile, "utf8")) as ScriptStep[]));
  const tick = arg("--tick");
  const srv = await startMockServer({
    port: Number(arg("--port") ?? process.env.RW_MOCK_RPC_PORT ?? 0),
    script,
    ...(tick === undefined ? {} : { tickMs: Number(tick) }),
    ...(argv.includes("--test-hooks") ? { testHooks: true } : {}),
    ...(argv.includes("--zero-projects") ? { zeroProjects: true } : {}),
  });
  process.stdout.write(`RW_RPC_URL=${srv.url}\nRW_HTTP_URL=${srv.httpUrl}\n`);
  const stop = (): void => void srv.close().then(() => process.exit(0));
  process.on("SIGINT", stop);
  process.on("SIGTERM", stop);
}

if (process.argv[1] !== undefined && import.meta.url === pathToFileURL(process.argv[1]).href) {
  void main(process.argv.slice(2));
}
