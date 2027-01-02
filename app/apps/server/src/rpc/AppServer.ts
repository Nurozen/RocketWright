/**
 * The app server (R6.1): one HTTP listener on 127.0.0.1 (port 0 by default)
 * serving
 *
 * - `ws://…/rpc`: IF10 WebSocket RPC (`@rw/contracts` `rpc.ts`): a `hello`
 *   frame, then exactly one response per request, plus pushes on
 *   subscriptions;
 * - `/mcp/live`: the live tools Lecturn calls (B9, D20): the broker tools and
 *   the project tools, one static bearer leased with `setLiveTools`, each
 *   broker call routed by `realpath(_meta["lecturn/context"].workspaceRoot)` to
 *   the open project;
 * - `GET /api/projects/:projectId/runs/:sim/:runId/series.csv` (G §4.2) and
 *   `.../events.json` (the run's flight events, for the plots' event lines), and
  *   `.../engine.json` (an engine run's record: provenance, design, samples),
  *   `.../visual.json` (a visual flow study's timeline, provenance visual), and
  *   `.../cfd.json` (an imported CFD dataset's record: provenance, columns).
 *
 * The RPC socket needs the per-launch secret (`rpcToken`, a `token=` query
 * parameter on the upgrade; `rpcUrl` carries it). The desktop hands it to the
 * renderer through the preload, browser mode through the page URL's fragment
 * (`#token=`, never sent to a server). A browser `Origin`, when present, must
 * also be the app's own (`allowedOrigin`); a missing `Origin` (a local
 * non-browser client) is accepted only with the token.
 *
 * Electron main shares that token with the renderer, so consent needs more
 * (D11): main claims the host channel with a second secret (`mainToken`,
 * printed on stdout only, never in env, which reaches Lecturn), and that socket
 * alone gets `role: "main"`: it receives `host.request`, may send `host.respond`
 * and may set `allow_outside` on `export.file`.
 *
 * One `ProjectHost` (sidecar, mirror, jobs) per open project. The agent is
 * Lecturn's (B17 removed the old chat engine and its `thread.*` and
 * `approval.*` methods). Test hooks
 * (`test.call`) exist only with `RW_TEST_HOOKS=1` (I12), or
 * `RW_TEST_SEED_THREADS=1` for `app_seed_thread` alone.
 *
 * Lecturn (B8, `lecturn/connection.ts`): with a `lecturn` link, every opened
 * project is registered as a Lecturn workspace by realpath (D13), the
 * `embed.*` methods answer from it, and its status and thread lists go out as
 * `lecturn.status` / `embed.threads` pushes (also sent to each new socket
 * right after `hello`).
 */
import { execFile } from "node:child_process";
import { randomBytes, timingSafeEqual } from "node:crypto";
import { createReadStream, existsSync, realpathSync, statSync } from "node:fs";
import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { basename, join, resolve, sep } from "node:path";
import type { Duplex } from "node:stream";
import {
  HOST_DECLINES,
  type HostDecline,
  RPC_METHODS,
  RPC_PATH,
  RPC_VERSION,
  SCHEMA_VERSION,
  TEST_HOOK_OPS,
  type BrokerArgs,
  type BrokerCapabilities,
  type BrokerOp,
  type BrokerResponse,
  type ExportPreview,
  type JsonObject,
  type MutationOut,
  type ProjectCopy,
  type ProjectInfo,
  type RpcMethod,
  type RpcResult,
  type RpcTopic,
  type RpcTopics,
  type SeedBundleArgs,
  type ServerFrame,
  type schema,
} from "@rw/contracts";
import { acceptUpgrade } from "@rw/contracts/ws";
import { BundleError, SEEDED_PICTURE_KIND, bundleThreadIds, completeRunIds, instantiateBundle, linkThreadSteps, parseThreadBundle, takePictures } from "../lecturn/bundle.ts";
import { workspaceRootOf, type LecturnLink, type LecturnLinkEvents } from "../lecturn/connection.ts";
import { RW_APP_ID } from "../lecturn/registration.ts";
import { BrokerArgsError, ViewportBroker } from "../broker/ViewportBroker.ts";
import { LIVE_MCP_PATH, createLiveMcpRequestHandler } from "../mcp/http.ts";
import { ProjectTools, threadLaunchUnavailable, type ProjectThreadStarter } from "../mcp/projectTools.ts";
import { LiveToolsBearer } from "../mcp/session-registry.ts";
import { ProjectHost } from "../project/ProjectHost.ts";
import { ProjectCreator, defaultProjectLocation, expandHome } from "../project/create.ts";
import { displayName, folderState, inspectFolder } from "../project/inspect.ts";
import { ThumbCacheError } from "../project/ThumbCache.ts";
import { sidecarBinary, sidecarEnv } from "../sidecar/SidecarClient.ts";
import type { BackoffOptions, SidecarConnection } from "../sidecar/SidecarSupervisor.ts";
import { RpcFail, toRpcError } from "./errors.ts";
import { HostChannel } from "./HostChannel.ts";
import { cfdImportArgs, checkFields, componentFacesArgs, componentOutlinesArgs, componentRemoveArgs, exportFileArgs, exportPreviewArgs, importFileArgs, isObject, libraryQuery, motorSearchArgs, motorShowArgs, optBool, optStr, partDraftArgs, partEditArgs, partGetArgs, partHelpArgs, partImportBodyArgs, partMeasureArgs, partNamesArgs, partSketchArgs, patchOps, projectCreateArgs, renderArgs, str, thrustcurveFetchQuery, thrustcurveSearchQuery } from "./params.ts";

/** Lecturn `apps.updateHostContext` caps the text at 4 KB. */
const HOST_CONTEXT_MAX_BYTES = 4096;

export interface AppServerOptions {
  host?: string;
  /** 0 (default) picks a free port; the bound port is in `url`. */
  port?: number;
  /** Accept `test.call` (default: `RW_TEST_HOOKS=1`). */
  testHooks?: boolean;
  /** Accept `test.call` for `app_seed_thread` alone (default: `RW_TEST_SEED_THREADS=1`). */
  seedThreads?: boolean;
  /** `hello.coreVersion`; default: `rocketwright --version` of the sidecar binary. */
  coreVersion?: string;
  bin?: string;
  stderr?: "inherit" | "ignore" | "pipe";
  backoff?: BackoffOptions;
  jobPollMs?: number;
  /** How long a broker op waits for `broker.respond` (default 10 s). */
  brokerTimeoutMs?: number;
  /** Sidecar connection factory (tests). */
  connect?: () => SidecarConnection;
  /** The RPC upgrade secret (default: 32 random bytes, base64url, per launch). */
  rpcToken?: string;
  /**
   * Builds the Lecturn link (B8; `createLecturnLink` in `cli.ts`). Null or
   * absent: no Lecturn, and the `embed.*` methods answer `internal`.
   */
  lecturn?: (events: LecturnLinkEvents) => LecturnLink | null;
  /** Starts the new thread `project_new` and `project_open` promise (default: the Lecturn link's, or none without one). */
  startThread?: ProjectThreadStarter;
  /** The dialog's and the whole call's time limits (tests; defaults in `projectTools.ts`). */
  projectToolLimits?: { dialogMs?: number; guardMs?: number };
  /** Diagnostics (default: stderr). */
  log?: (line: string) => void;
}

interface Conn {
  id: number;
  /** Passed the token (and Origin) check on the upgrade; only such sockets are ever in `conns`. */
  authed: boolean;
  /** `main` only after this socket claimed the host channel with `mainToken` (D11). */
  role: "client" | "main";
  send(frame: ServerFrame): void;
  close(): void;
  subs: Set<string>;
}

type Sub = { conn: Conn; projectId: string; kind: "project" };

type Handler<M extends RpcMethod> = (conn: Conn, params: JsonObject, after: (fn: () => void) => void) => RpcResult<M> | Promise<RpcResult<M>>;

/** `rocketwright --version` → `0.1.0`; `unknown` if it cannot run. */
export function probeCoreVersion(bin?: string): Promise<string> {
  return new Promise((ok) => {
    execFile(sidecarBinary(bin), ["--version"], { env: sidecarEnv(), timeout: 10_000 }, (err, stdout) => {
      const m = /(\d+\.\d+\.\d+\S*)/.exec(String(stdout));
      ok(err === null && m?.[1] !== undefined ? m[1] : "unknown");
    });
  });
}

/**
 * Whether a browser `Origin` is one of the app's own pages (localhost or
 * `app://`). A missing or empty Origin is not (it proves nothing); the RPC
 * upgrade accepts that case only with the token.
 */
export function allowedOrigin(origin: string | undefined): boolean {
  if (origin === undefined || origin === "" || origin === "null") return false;
  if (origin.startsWith("app://")) return true;
  try {
    const u = new URL(origin);
    return (u.protocol === "http:" || u.protocol === "https:") && ["127.0.0.1", "localhost", "[::1]"].includes(u.hostname);
  } catch {
    return false;
  }
}


/** The CORS grant for the app's own pages on another local origin; none for any other page. */
function corsFor(req: IncomingMessage): Record<string, string> {
  const origin = req.headers.origin;
  return origin !== undefined && allowedOrigin(origin) ? { "access-control-allow-origin": origin, vary: "Origin" } : {};
}

const RUN_FILE_RE = /^\/api\/projects\/([^/]+)\/runs\/([^/]+)\/([^/]+)\/(series\.csv|events\.json|engine\.json|visual\.json|cfd\.json)$/;
const RUN_FILE_TYPE: Record<string, string> = { "series.csv": "text/csv; charset=utf-8", "events.json": "application/json", "engine.json": "application/json", "visual.json": "application/json", "cfd.json": "application/json" };
const SAFE_SEGMENT = /^[A-Za-z0-9._-]+$/;
/** PNG only: the drawing's SVG could run script if opened as a page on this origin. */
const RENDER_FILE_RE = /^\/api\/projects\/([^/]+)\/renders\/([^/]+\.png)$/;

/** A mesh of a custom part, or of a component to pick a face of, named by its hash (`PART_MESH_PATH`). */
const PART_MESH_RE = /^\/api\/projects\/([^/]+)\/parts\/meshes\/([0-9a-f]{64})$/;
/** Where the sidecar keeps them (`rw-project`, `cad/meshes.rs`). */
const PART_MESH_DIR = [".rw", "cache", "parts"] as const;

/** `realpath`, or `path` itself when it cannot be resolved. */
function realpathOr(path: string): string {
  try {
    return realpathSync(path);
  } catch {
    return path;
  }
}

/** Constant-time comparison of a presented RPC token with the expected one. */
export function tokenMatches(presented: string | null, expected: string): boolean {
  if (presented === null || presented === "") return false;
  const a = Buffer.from(presented);
  const b = Buffer.from(expected);
  return a.length === b.length && timingSafeEqual(a, b);
}

export class AppServer {
  readonly testHooks: boolean;
  readonly coreVersion: string;
  /** The per-launch RPC upgrade secret (see the module doc). */
  readonly rpcToken: string;
  /** The secret that makes a socket Electron main's (D11); the CLI prints it on stdout and nothing else may hold it. */
  readonly mainToken: string = randomBytes(32).toString("base64url");
  /** Consent requests to Electron main (D11). */
  readonly hostChannel = new HostChannel<Conn>();
  /** Agent viewport tools and test hooks, forwarded to the web host over `broker.*`. */
  readonly broker: ViewportBroker;
  /** The live route's static bearer (B9), leased to Lecturn with the URL. */
  readonly liveBearer = new LiveToolsBearer();
  private readonly opts: AppServerOptions;
  private readonly http: Server;
  private readonly projects = new Map<string, ProjectHost>();
  /** Opens in progress, by realpath: two spellings of one folder must share a sidecar. */
  private readonly opening = new Map<string, Promise<ProjectHost>>();
  /** Project ids of projects still starting. */
  private readonly reserved = new Set<string>();
  private readonly conns = new Set<Conn>();
  private readonly subs = new Map<string, Sub>();
  private port = 0;
  private counter = 0;
  /** The Lecturn link (null without one). */
  readonly lecturn: LecturnLink | null;
  private readonly log: (line: string) => void;
  private readonly creator: ProjectCreator;
  private readonly liveHandler: (req: IncomingMessage, res: ServerResponse) => void;

  private constructor(opts: AppServerOptions, coreVersion: string) {
    this.opts = opts;
    this.creator = new ProjectCreator(opts.bin);
    this.log = opts.log ?? ((line) => process.stderr.write(`${line}\n`));
    this.lecturn =
      opts.lecturn?.({
        status: (status) => this.broadcast("lecturn.status", status),
        threads: (projectId, threads) => this.broadcast("embed.threads", { projectId, threads }),
        log: this.log,
      }) ?? null;
    this.testHooks = opts.testHooks ?? process.env.RW_TEST_HOOKS === "1";
    this.broker = new ViewportBroker({ testHooks: this.testHooks, log: this.log, ...(opts.seedThreads === undefined ? {} : { seedThreads: opts.seedThreads }), ...(opts.brokerTimeoutMs === undefined ? {} : { timeoutMs: opts.brokerTimeoutMs }) });
    this.coreVersion = coreVersion;
    this.rpcToken = opts.rpcToken ?? randomBytes(32).toString("base64url");
    const projectTools = new ProjectTools({
      askHost: (request, signal) => this.hostChannel.request(request, signal),
      show: (show) => this.broadcast("host.show", show, (c) => c.role === "main"),
      create: (args) => this.creator.create(args),
      collisions: (dir) => this.creator.collisions(dir),
      open: (dir) => this.openProject(dir),
      isOpen: (dir) => this.openHost(dir) !== undefined,
      startThread: opts.startThread ?? (this.lecturn === null ? threadLaunchUnavailable : (start) => this.lecturn!.startThreadInProject(start)),
      ...opts.projectToolLimits,
    });
    this.liveHandler = createLiveMcpRequestHandler({ broker: this.broker, projectTools, bearer: this.liveBearer, projectOf: (root) => this.projectForWorkspaceRoot(root) });
    this.http = createServer((req, res) => this.request(req, res));
    this.http.on("upgrade", (req: IncomingMessage, socket: Duplex) => this.upgrade(req, socket));
  }

  static async start(opts: AppServerOptions = {}): Promise<AppServer> {
    const s = new AppServer(opts, opts.coreVersion ?? (await probeCoreVersion(opts.bin)));
    await new Promise<void>((ok, fail) => {
      s.http.once("error", fail);
      s.http.listen(opts.port ?? 0, opts.host ?? "127.0.0.1", () => ok());
    });
    s.port = (s.http.address() as AddressInfo).port;
    // Connects in the background; `embed.*` calls wait for it. The live tools
    // are leased once connected (B9); the helper keeps the lease beating.
    void s.lecturn?.start();
    s.lecturn?.publishLiveTools({ url: s.liveMcpUrl, bearer: s.liveBearer.token }).catch((e: unknown) => s.log(`lecturn: setLiveTools: ${e instanceof Error ? e.message : String(e)}`));
    return s;
  }

  get url(): string {
    return `http://127.0.0.1:${this.port}`;
  }

  /** The RPC socket URL with the token (`?token=`); hand it only to the app's own windows and drivers. */
  get rpcUrl(): string {
    return `ws://127.0.0.1:${this.port}${RPC_PATH}?token=${encodeURIComponent(this.rpcToken)}`;
  }

  /** `http://127.0.0.1:<port>/mcp/live` (B9). */
  get liveMcpUrl(): string {
    return `${this.url}${LIVE_MCP_PATH}`;
  }

  /** The open project whose directory's realpath is `workspaceRoot` (live routing, B9; D13). */
  projectForWorkspaceRoot(workspaceRoot: string): string | undefined {
    for (const p of this.projects.values()) if (realpathOr(p.info.dir) === workspaceRoot) return p.info.projectId;
    return undefined;
  }

  /** An open project's host. */
  project(projectId: string): ProjectHost {
    const p = this.projects.get(projectId);
    if (p === undefined) throw new RpcFail("not_found", `no project ${projectId}`);
    return p;
  }

  listProjects(): ProjectInfo[] {
    return [...this.projects.values()].map((p) => ({ ...p.info }));
  }

  /** Opens (or returns) the project at `dir` (any spelling of it: compared by realpath, D13), spawning its sidecar. */
  async openProject(dir: string): Promise<ProjectInfo> {
    const abs = resolve(dir);
    const real = realpathOr(abs);
    const open = this.openHost(abs);
    if (open !== undefined) return { ...open.info };
    let pending = this.opening.get(real);
    if (pending === undefined) {
      pending = this.spawnProject(abs);
      this.opening.set(real, pending);
      pending.then(
        () => this.opening.delete(real),
        () => this.opening.delete(real),
      );
    }
    return { ...(await pending).info };
  }

  /** The open project at `abs`, under any spelling of it. */
  private openHost(abs: string): ProjectHost | undefined {
    const real = realpathOr(abs);
    for (const p of this.projects.values()) if (p.info.dir === abs || realpathOr(p.info.dir) === real) return p;
    return undefined;
  }

  async closeProject(projectId: string): Promise<void> {
    const p = this.project(projectId);
    this.projects.delete(projectId);
    this.lecturn?.removeProject(projectId);
    for (const [id, s] of [...this.subs]) if (s.projectId === projectId) this.dropSub(id);
    this.broker.dropProject(projectId);
    try {
      await p.close();
    } finally {
      // After the sidecar is gone: a listener may reopen the folder at once.
      this.broadcast("project.closed", { projectId });
    }
  }

  /** Sends a broker op to the project's registered viewport host (IF11). */
  requestBroker<O extends BrokerOp>(projectId: string, op: O, args: BrokerArgs[O], threadId: string | null): Promise<BrokerResponse<O>> {
    return this.broker.request(projectId, op, args, threadId);
  }

  async close(): Promise<void> {
    this.hostChannel.failAll("the app server is closing");
    for (const c of [...this.conns]) c.close();
    await Promise.all([...this.projects.keys()].map((id) => this.closeProject(id).catch(() => undefined)));
    await Promise.all([...this.opening.values()].map((p) => p.then((h) => h.close()).catch(() => undefined)));
    await this.lecturn?.close().catch(() => undefined);
    await new Promise<void>((ok) => {
      this.http.closeAllConnections();
      this.http.close(() => ok());
    });
  }

  // ---- projects ----

  private async spawnProject(dir: string): Promise<ProjectHost> {
    let st;
    try {
      st = statSync(dir);
    } catch {
      throw new RpcFail("not_found", `no such directory ${dir}`);
    }
    if (!st.isDirectory()) throw new RpcFail("invalid_params", `${dir} is not a directory`);
    const base = basename(dir).toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "project";
    let projectId = base;
    for (let n = 2; this.projects.has(projectId) || this.reserved.has(projectId); n++) projectId = `${base}-${n}`;
    this.reserved.add(projectId);
    const info: ProjectInfo = { projectId, dir, name: displayName(dir) };
    const host = new ProjectHost(
      {
        info,
        ...(this.opts.bin === undefined ? {} : { bin: this.opts.bin }),
        ...(this.opts.stderr === undefined ? {} : { stderr: this.opts.stderr }),
        ...(this.opts.backoff === undefined ? {} : { backoff: this.opts.backoff }),
        ...(this.opts.jobPollMs === undefined ? {} : { jobPollMs: this.opts.jobPollMs }),
        ...(this.opts.connect === undefined ? {} : { connect: this.opts.connect }),
        broker: this.broker,
        ...(this.broker.seedThreads && this.lecturn !== null ? { seedBundle: (args: SeedBundleArgs) => this.seedLecturnBundle(info, args) } : {}),
      },
      {
        patch: (patch) => {
          for (const [subscriptionId, s] of this.subs) {
            if (s.kind === "project" && s.projectId === projectId) this.push(s.conn, "project.patch", { subscriptionId, patch });
          }
        },
        updated: (project) => {
          this.broadcast("project.updated", { project });
          this.lecturn?.renameProject(project.projectId, project.name).catch((e: unknown) => this.log(`lecturn: retitling ${project.dir}: ${e instanceof Error ? e.message : String(e)}`));
        },
      },
    );
    try {
      await host.start();
    } catch (e) {
      await host.close().catch(() => undefined);
      throw new RpcFail("sidecar_unavailable", `sidecar failed to start for ${dir}: ${e instanceof Error ? e.message : String(e)}`);
    } finally {
      this.reserved.delete(projectId);
    }
    this.projects.set(projectId, host);
    // Electron main's socket (D2) learns every opened project from this push.
    this.broadcast("project.opened", { project: { ...info } });
    // D13: its Lecturn workspace is the realpath; `embed.*` calls wait for it.
    this.lecturn?.addProject(info).catch((e: unknown) => this.log(`lecturn: ensureWorkspace for ${dir}: ${e instanceof Error ? e.message : String(e)}`));
    return host;
  }

  // ---- HTTP ----

  private request(req: IncomingMessage, res: ServerResponse): void {
    const path = (req.url ?? "/").split("?")[0] ?? "/";
    if (path === LIVE_MCP_PATH) return this.liveHandler(req, res);
    const m = RUN_FILE_RE.exec(path);
    if (m !== null && req.method === "GET") return this.runFile(req, res, m[1]!, m[2]!, m[3]!, m[4]!);
    const r = RENDER_FILE_RE.exec(path);
    if (r !== null && req.method === "GET") return this.renderFile(res, r[1]!, r[2]!);
    const mesh = PART_MESH_RE.exec(path);
    if (mesh !== null && req.method === "GET") return void this.partMesh(req, res, mesh[1]!, mesh[2]!);
    res.writeHead(404, { "content-type": "text/plain" }).end("not found");
  }

  /**
   * A drawing `render` wrote under the project's `renders/`. The sidecar's
   * tool result names the file but the host keeps only its structured part,
   * so the window loads the picture from here. An `<img>` needs no CORS grant.
   */
  private renderFile(res: ServerResponse, rawProject: string, rawName: string): void {
    const notFound = () => void res.writeHead(404, { "content-type": "text/plain" }).end("not found");
    let projectId: string;
    let name: string;
    try {
      projectId = decodeURIComponent(rawProject);
      name = decodeURIComponent(rawName);
    } catch {
      return notFound();
    }
    const p = this.projects.get(projectId);
    if (p === undefined || !SAFE_SEGMENT.test(name)) return notFound();
    // The realpath check keeps a symlink in `renders/` from reaching outside the folder.
    const real = realpathOr(join(p.info.dir, "renders", name));
    if (!real.startsWith(`${join(realpathOr(p.info.dir), "renders")}${sep}`) || statSync(real, { throwIfNoEntry: false })?.isFile() !== true) return notFound();
    res.writeHead(200, { "content-type": "image/png", "cache-control": "no-store", "x-content-type-options": "nosniff" });
    createReadStream(real)
      .on("error", () => res.destroy())
      .pipe(res);
  }

  /**
   * Run series and events for the plots. The web bundle is served from another
   * local origin (the desktop's static server, `vite preview`), so the app's own
   * origins (`allowedOrigin`) get a CORS grant; any other page gets none.
   */
  private runFile(req: IncomingMessage, res: ServerResponse, projectId: string, sim: string, runId: string, name: string): void {
    const p = this.projects.get(decodeURIComponent(projectId));
    const segs = [decodeURIComponent(sim), decodeURIComponent(runId)];
    if (p === undefined || !segs.every((s) => SAFE_SEGMENT.test(s) && s !== "." && s !== "..")) {
      res.writeHead(404, { "content-type": "text/plain" }).end("not found");
      return;
    }
    const file = join(p.info.dir, "runs", segs[0]!, segs[1]!, name);
    if (!existsSync(file)) {
      res.writeHead(404, { "content-type": "text/plain" }).end("not found");
      return;
    }
    res.writeHead(200, { "content-type": RUN_FILE_TYPE[name]!, "cache-control": "no-store", ...corsFor(req) });
    createReadStream(file).pipe(res);
  }

  /**
   * A mesh from the sidecar's cache, as it is on disk. The page checks it
   * against the hash it asked for, so a damaged file is found there. Where the
   * sidecar does not use the folder (it is a link), it has the file in memory.
   */
  private async partMesh(req: IncomingMessage, res: ServerResponse, rawProject: string, key: string): Promise<void> {
    const cors = corsFor(req);
    const notFound = () => void res.writeHead(404, { "content-type": "text/plain", ...cors }).end("not found");
    let projectId: string;
    try {
      projectId = decodeURIComponent(rawProject);
    } catch {
      return notFound();
    }
    const p = this.projects.get(projectId);
    if (p === undefined) return notFound();
    // As for a drawing: a link in the folder does not lead out of it.
    const real = realpathOr(join(p.info.dir, ...PART_MESH_DIR, `${key}.rwmesh`));
    const stat = real.startsWith(`${join(realpathOr(p.info.dir), ...PART_MESH_DIR)}${sep}`) ? statSync(real, { throwIfNoEntry: false }) : undefined;
    const head = (length: number) => ({ "content-type": "application/octet-stream", "content-length": length, "cache-control": "private, max-age=31536000, immutable", "x-content-type-options": "nosniff", ...cors });
    if (stat?.isFile() !== true) {
      const held = await p.sidecar.readMesh(key).catch(() => undefined);
      return held === undefined ? notFound() : void res.writeHead(200, head(held.length)).end(held);
    }
    res.writeHead(200, head(stat.size));
    createReadStream(real)
      .on("error", () => res.destroy())
      .pipe(res);
  }

  // ---- WebSocket RPC ----

  private upgrade(req: IncomingMessage, socket: Duplex): void {
    const url = new URL(req.url ?? "/", "http://127.0.0.1");
    const host = (req.headers.host ?? "").replace(/:\d+$/, "");
    if (url.pathname !== RPC_PATH || !["127.0.0.1", "localhost", "[::1]"].includes(host)) {
      socket.end("HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n");
      return;
    }
    if (!tokenMatches(url.searchParams.get("token"), this.rpcToken)) {
      socket.end("HTTP/1.1 401 Unauthorized\r\nConnection: close\r\n\r\n");
      return;
    }
    // A browser page (it always sends Origin) must be the app's own, even with the token.
    const origin = req.headers.origin;
    if (origin !== undefined && !allowedOrigin(origin)) {
      socket.end("HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n");
      return;
    }
    const conn: Conn = { id: ++this.counter, authed: true, role: "client", send: () => undefined, close: () => undefined, subs: new Set() };
    const ws = acceptUpgrade(req, socket, () => ({
      message: (text) => void this.receive(conn, text),
      close: () => this.disconnect(conn),
    }));
    if (ws === null) return;
    conn.send = (f) => ws.send(JSON.stringify(f));
    conn.close = () => ws.close(1001, "server closing");
    this.conns.add(conn);
    conn.send({ kind: "hello", rpc: RPC_VERSION, schema: SCHEMA_VERSION, coreVersion: this.coreVersion, testHooks: this.testHooks });
    if (this.lecturn !== null) {
      this.push(conn, "lecturn.status", this.lecturn.status);
      for (const list of this.lecturn.threadLists()) this.push(conn, "embed.threads", list);
    }
  }

  /**
   * `app_seed_thread` with a Lecturn bundle (B13, RW_TEST_HOOKS or RW_TEST_SEED_THREADS only): the
   * bundle for this project (its realpath and name, timestamps at `now`,
   * `{runId:<sim>}` as the sim's complete run, B14, and each thread's step
   * links in its appData for the pane strip's thread history; its pictures
   * go to the project),
   * imported through the link; resolves with the imported threads' ids in
   * bundle order once the project's thread list shows them.
   */
  private async seedLecturnBundle(info: ProjectInfo, args: SeedBundleArgs): Promise<string[]> {
    const link = this.lecturnFor("app_seed_thread");
    let bundle;
    try {
      const runIds = completeRunIds(this.projects.get(info.projectId)?.snapshot().runs.runs ?? []);
      bundle = linkThreadSteps(instantiateBundle(parseThreadBundle(args.bundle), { workspaceRoot: workspaceRootOf(info.dir), projectName: info.name, runIds, ...(args.now === undefined ? {} : { now: args.now }) }));
    } catch (e) {
      if (e instanceof BundleError) throw new BrokerArgsError(`app_seed_thread: ${e.message}`);
      throw e;
    }
    if (bundle.appId !== RW_APP_ID) throw new BrokerArgsError(`app_seed_thread: the bundle belongs to ${bundle.appId}, not ${RW_APP_ID}`);
    if (bundle.projects.length !== 1) throw new BrokerArgsError("app_seed_thread: a fixture bundle holds exactly one project");
    const { bundle: threads, pictures } = takePictures(bundle);
    for (const p of pictures) await this.projects.get(info.projectId)?.storePicture(SEEDED_PICTURE_KIND, p.dataBase64);
    await link.importThreads(info.projectId, threads);
    return link.waitForThreads(info.projectId, bundleThreadIds(bundle));
  }

  /** The Lecturn link, or `internal` when there is none. */
  private lecturnFor(method: string): LecturnLink {
    if (this.lecturn === null) throw new RpcFail("internal", `${method}: Lecturn is not configured`);
    return this.lecturn;
  }

  /** Runs a Lecturn call, reporting its failure as `internal`. */
  private async viaLecturn<T>(method: string, fn: (link: LecturnLink) => Promise<T>): Promise<T> {
    const link = this.lecturnFor(method);
    try {
      return await fn(link);
    } catch (e) {
      if (e instanceof RpcFail) throw e;
      throw new RpcFail("internal", `${method}: ${e instanceof Error ? e.message : String(e)}`);
    }
  }

  private disconnect(conn: Conn): void {
    if (!this.conns.delete(conn)) return;
    for (const id of [...conn.subs]) this.dropSub(id);
    this.broker.dropOwner(conn);
    this.hostChannel.dropOwner(conn);
    for (const host of this.projects.values()) void host.setDrafts(conn, []).catch(() => undefined);
  }

  private async receive(conn: Conn, raw: string): Promise<void> {
    let frame: unknown;
    try {
      frame = JSON.parse(raw);
    } catch {
      return; // no id to answer
    }
    if (!isObject(frame) || frame.kind !== "request" || typeof frame.id !== "number" || !Number.isInteger(frame.id)) return;
    const id = frame.id;
    const deferred: (() => void)[] = [];
    try {
      const method = frame.method;
      if (typeof method !== "string" || !(RPC_METHODS as readonly string[]).includes(method)) {
        throw new RpcFail("invalid_params", `unknown method ${String(method)}`);
      }
      const params = frame.params ?? {};
      if (!isObject(params)) throw new RpcFail("invalid_params", "params must be an object");
      // Here, for every method: a handler reads only the fields it knows, so an unknown one would otherwise be dropped silently.
      checkFields(method as RpcMethod, params);
      const h = this.handlers[method as RpcMethod] as Handler<RpcMethod>;
      const result = await h(conn, params, (fn) => deferred.push(fn));
      conn.send({ kind: "response", id, ok: true, result } as ServerFrame);
    } catch (e) {
      conn.send({ kind: "response", id, ok: false, error: toRpcError(e) });
      return;
    }
    for (const fn of deferred) fn();
  }

  private push<T extends RpcTopic>(conn: Conn, topic: T, payload: RpcTopics[T]): void {
    if (this.conns.has(conn)) conn.send({ kind: "push", topic, payload } as ServerFrame);
  }

  private broadcast<T extends RpcTopic>(topic: T, payload: RpcTopics[T], to: (c: Conn) => boolean = () => true): void {
    for (const c of this.conns) if (to(c)) this.push(c, topic, payload);
  }

  private addSub(sub: Sub): string {
    const id = `sub-${++this.counter}`;
    this.subs.set(id, sub);
    sub.conn.subs.add(id);
    return id;
  }

  private dropSub(id: string): void {
    const sub = this.subs.get(id);
    if (sub === undefined) return;
    sub.conn.subs.delete(id);
    this.subs.delete(id);
    // A window that has left a project keeps no drafts there, and says so nowhere: its socket is the app's and stays open.
    const stays = [...sub.conn.subs].some((other) => this.subs.get(other)?.projectId === sub.projectId);
    if (!stays) void this.projects.get(sub.projectId)?.setDrafts(sub.conn, []).catch(() => undefined);
  }

  private hostOf(params: JsonObject): ProjectHost {
    return this.project(str(params, "projectId"));
  }

  private readonly handlers: { [M in RpcMethod]: Handler<M> } = {
    "project.list": () => ({ projects: this.listProjects() }),

    // Only this handler refuses a folder with no project: `--project` and `make dev` call `openProject` and keep their path.
    "project.open": async (_c, params) => {
      const dir = resolve(expandHome(str(params, "dir")));
      if (this.openHost(dir) === undefined) {
        const state = folderState(dir);
        if (state === "empty" || state === "folder") throw new RpcFail("not_a_project", `${dir} holds no RocketWright project`);
      }
      return { project: await this.openProject(dir) };
    },

    "project.close": async (conn, params) => {
      const p = this.hostOf(params);
      for (const id of [...conn.subs]) if (this.subs.get(id)?.projectId === p.info.projectId) this.dropSub(id);
      // The sidecar stops once no window holds a subscription on the project.
      if (![...this.subs.values()].some((s) => s.projectId === p.info.projectId)) await this.closeProject(p.info.projectId);
      return {};
    },

    "project.create": async (_c, params) => {
      const args = projectCreateArgs(params);
      const project = await this.openProject(await this.creator.create(args));
      if (args.ork === undefined || project.name === args.name) return { project };
      // `rw import ork` names the project after the rocket in the file; the person named it in the dialog.
      try {
        return { project: await this.project(project.projectId).setName(args.name) };
      } catch (e) {
        // The project exists and is open: reporting a failure would invite a retry that answers `conflict`.
        this.log(`project.create: naming ${project.dir}: ${e instanceof Error ? e.message : String(e)}`);
        return { project };
      }
    },

    "project.inspect": (_c, params) => inspectFolder(resolve(expandHome(str(params, "dir"))), (dir) => this.creator.collisions(dir)),

    "project.defaults": () => ({ location: defaultProjectLocation() }),

    "project.rename": async (_c, params) => ({ project: await this.hostOf(params).setName(str(params, "name")) }),

    // Only a sidecar that has given up: a live one may be mid-write, and one already restarting must not start twice.
    "project.restartSidecar": (_c, params) => {
      const p = this.hostOf(params);
      if (p.sidecar.state === "failed") p.sidecar.restart();
      return {};
    },

    "project.subscribe": (conn, params, after) => {
      const p = this.hostOf(params);
      const subscriptionId = this.addSub({ conn, projectId: p.info.projectId, kind: "project" });
      after(() => this.push(conn, "project.snapshot", { subscriptionId, snapshot: p.snapshot() }));
      return { subscriptionId, snapshot: p.snapshot() };
    },

    "project.unsubscribe": (conn, params) => {
      const id = str(params, "subscriptionId");
      if (!conn.subs.has(id)) throw new RpcFail("not_found", `no subscription ${id}`);
      this.dropSub(id);
      return {};
    },

    "model.patch": (_c, params) => this.hostOf(params).patchModel(patchOps(params), { dry_run: optBool(params, "dry_run") ?? false, solids: optBool(params, "solids") }, optStr(params, "label")),

    "model.get": (_c, params) => this.hostOf(params).modelAt(optStr(params, "version"), optStr(params, "config")),

    "check.run": (_c, params) => this.hostOf(params).runCheck(optStr(params, "config"), optBool(params, "strict")),

    "sim.run": (_c, params) => this.hostOf(params).runSim(str(params, "sim"), optBool(params, "force")),

    "job.cancel": (_c, params) => this.hostOf(params).cancelJob(str(params, "jobId")),

    "history.compare": (_c, params) => this.hostOf(params).compare(str(params, "a"), str(params, "b")),

    "history.tag": (_c, params) => this.hostOf(params).tag(str(params, "name"), optStr(params, "version")),

    "history.restore": (_c, params) => this.hostOf(params).restore(str(params, "version"), optBool(params, "dry_run") ?? false),

    "library.search": (_c, params) => this.hostOf(params).librarySearch(libraryQuery(params)),

    "thumb.get": (_c, params) => {
      try {
        return { thumbs: this.hostOf(params).thumbs.get(str(params, "model_hash")) };
      } catch (e) {
        if (e instanceof ThumbCacheError) throw new RpcFail("invalid_params", e.message);
        throw e;
      }
    },

    "thumb.put": (_c, params) => {
      try {
        this.hostOf(params).thumbs.put(str(params, "model_hash"), str(params, "id"), str(params, "png_base64"));
        return {};
      } catch (e) {
        if (e instanceof ThumbCacheError) throw new RpcFail("invalid_params", e.message);
        throw e;
      }
    },

    "engine.design": (_c, params) => this.hostOf(params).engineDesign(str(params, "engine")),

    "engine.simulate": (_c, params) => this.hostOf(params).engineSimulate(str(params, "engine"), optStr(params, "duration")),

    "cfd.import": (_c, params) => this.hostOf(params).cfdImport(cfdImportArgs(params)),

    "cfd.list": (_c, params) => this.hostOf(params).cfdList(),

    "motor.thrustcurveSearch": (_c, params) => this.hostOf(params).thrustcurveSearch(thrustcurveSearchQuery(params)),

    "motor.thrustcurveFetch": (_c, params) => this.hostOf(params).thrustcurveFetch(thrustcurveFetchQuery(params)),

    "component.remove": (_c, params) => this.hostOf(params).tool<MutationOut>("component_remove", { ...componentRemoveArgs(params) }, optStr(params, "label")),

    "part.list": (_c, params) => this.hostOf(params).tool<schema.PartListOut>("part_list", {}),

    "part.get": (_c, params) => this.hostOf(params).tool<schema.PartGetOut>("part_get", { ...partGetArgs(params) }),

    "part.edit": (_c, params) => this.hostOf(params).tool<schema.PartEditOut>("part_edit", { ...partEditArgs(params) }),

    "part.measure": (_c, params) => this.hostOf(params).tool<schema.PartMeasureOut>("part_measure", { ...partMeasureArgs(params) }),

    "part.names": (_c, params) => this.hostOf(params).tool<schema.PartNamesOut>("part_names", { ...partNamesArgs(params) }),

    "component.faces": (_c, params) => this.hostOf(params).tool<schema.ComponentFacesOut>("component_faces", { ...componentFacesArgs(params) }),
    "component.outlines": (_c, params) => this.hostOf(params).tool<schema.ComponentOutlinesOut>("component_outlines", { ...componentOutlinesArgs(params) }),

    "part.importBody": (_c, params) => {
      const args = partImportBodyArgs(params);
      return this.hostOf(params).tool<schema.PartImportBodyOut>("part_import_body", { ...args, path: expandHome(args.path) });
    },

    "part.sketch": (_c, params) => this.hostOf(params).tool<schema.PartSketchOut>("part_sketch", { ...partSketchArgs(params) }),

    "part.help": (_c, params) => this.hostOf(params).tool<schema.PartHelpOut>("part_help", { ...partHelpArgs(params) }),

    "part.draft": async (conn, params) => {
      const { parts } = partDraftArgs(params);
      await this.hostOf(params).setDrafts(conn, parts);
      return {};
    },

    // Neither is a tool an agent is told of: a person's way back from an agent's turn (R12.1).
    "snapshot.list": (_c, params) => this.hostOf(params).tool<{ snapshots: ProjectCopy[] }>("snapshot_list", {}),

    "snapshot.restore": (_c, params) => this.hostOf(params).tool<MutationOut>("snapshot_restore", { id: str(params, "id")!, dry_run: optBool(params, "dry_run") ?? false }),

    // Browser mode types the path (D18), and the sidecar reads a leading `~` as a folder in the project.
    "import.file": (_c, params) => {
      const args = importFileArgs(params);
      return this.hostOf(params).tool<schema.ImportOut>("import_file", { ...args, path: expandHome(args.path) });
    },

    "export.file": (conn, params) => {
      const args = exportFileArgs(params);
      // Writing outside the project needs main's role-bound socket (D11); the page's token alone must not write anywhere (D18).
      if (args.allow_outside === true && conn.role !== "main") throw new RpcFail("forbidden", "export.file: allow_outside is refused on this socket");
      // A dry run may come without a path (it writes nothing); the part options pass through as checked.
      const path = args.path === undefined || args.path === null ? {} : { path: expandHome(args.path) };
      return this.hostOf(params).tool<schema.ExportOut>("export_file", { ...args, ...path });
    },

    // Read only and never the agent's: the sidecar's unlisted `export_preview` meshes the solids a dry run would report.
    "export.preview": (_c, params) => this.hostOf(params).tool<ExportPreview>("export_preview", { ...exportPreviewArgs(params) }),

    render: (_c, params) => this.hostOf(params).tool<schema.RenderResult>("render", { ...renderArgs(params) }),

    "motor.search": (_c, params) => this.hostOf(params).tool<schema.MotorSearchOut>("motor_search", { ...motorSearchArgs(params) }),

    "motor.show": (_c, params) => this.hostOf(params).tool<schema.MotorShowOut>("motor_show", { ...motorShowArgs(params) }),

    "run.delete": (_c, params) => this.hostOf(params).deleteRun(str(params, "run"), optBool(params, "dry_run") ?? false),

    "broker.hostRegister": (conn, params) => {
      const p = this.hostOf(params);
      const hostId = str(params, "hostId");
      const caps = params.capabilities;
      if (!isObject(caps) || !Array.isArray(caps.ops) || (caps.backend !== "webgpu" && caps.backend !== "webgl2")) {
        throw new RpcFail("invalid_params", "capabilities: expected {ops, backend}");
      }
      this.broker.register(p.info.projectId, {
        owner: conn,
        hostId,
        capabilities: caps as unknown as BrokerCapabilities,
        send: (req) => this.push(conn, "broker.request", req),
      });
      return {};
    },

    "broker.respond": (conn, params) => {
      const requestId = str(params, "requestId");
      if (typeof params.ok !== "boolean") throw new RpcFail("invalid_params", "ok: expected a boolean");
      if (!this.broker.respond(conn, params as unknown as BrokerResponse)) throw new RpcFail("not_found", `no pending broker request ${requestId}`);
      return {};
    },

    "embed.target": (_c, params) => {
      const p = this.hostOf(params);
      const threadId = optStr(params, "threadId");
      return this.viaLecturn("embed.target", (l) => l.embedTarget(p.info.projectId, threadId));
    },

    "embed.refreshToken": (_c, params) => {
      const p = this.hostOf(params);
      return this.viaLecturn("embed.refreshToken", (l) => l.refreshToken(p.info.projectId));
    },

    "embed.setThreadAppData": async (_c, params) => {
      const p = this.hostOf(params);
      const threadId = str(params, "threadId");
      const { appData, subtitle } = params;
      if (appData !== null && typeof appData !== "string") throw new RpcFail("invalid_params", "appData: expected a string or null");
      if (typeof appData === "string" && Buffer.byteLength(appData) > 1024) throw new RpcFail("invalid_params", "appData: at most 1024 bytes");
      if (subtitle !== undefined && subtitle !== null && (typeof subtitle !== "string" || subtitle.length > 80)) {
        throw new RpcFail("invalid_params", "subtitle: expected a string of at most 80 characters, or null");
      }
      await this.viaLecturn("embed.setThreadAppData", (l) => (subtitle === undefined ? l.setThreadAppData(p.info.projectId, threadId, appData) : l.setThreadAppData(p.info.projectId, threadId, appData, subtitle)));
      return {};
    },

    "embed.createThread": async (_c, params) => {
      const p = this.hostOf(params);
      const title = str(params, "title");
      const { appData } = params;
      if (typeof appData !== "string" || Buffer.byteLength(appData) > 1024) throw new RpcFail("invalid_params", "appData: expected a string of at most 1024 bytes");
      return { threadId: await this.viaLecturn("embed.createThread", (l) => l.createThread(p.info.projectId, title, appData)) };
    },

    "embed.setHostContext": async (_c, params) => {
      const p = this.hostOf(params);
      const { text } = params;
      if (typeof text !== "string") throw new RpcFail("invalid_params", "text: expected a string");
      if (Buffer.byteLength(text) > HOST_CONTEXT_MAX_BYTES) throw new RpcFail("invalid_params", `text: at most ${HOST_CONTEXT_MAX_BYTES} bytes`);
      await this.viaLecturn("embed.setHostContext", (l) => l.updateHostContext(p.info.projectId, text));
      return { applied: true };
    },

    "host.register": (conn, params) => {
      // One message for a wrong secret and a taken channel: a caller learns nothing about either.
      if (!tokenMatches(str(params, "token"), this.mainToken) || !this.hostChannel.claim(conn, (request) => this.push(conn, "host.request", request))) {
        throw new RpcFail("forbidden", "host.register: refused");
      }
      conn.role = "main";
      return {};
    },

    "host.respond": (conn, params) => {
      // Before any parsing, so a token-only socket learns nothing about what is pending.
      if (conn.role !== "main") throw new RpcFail("forbidden", "host.respond: refused on this socket");
      const requestId = str(params, "requestId");
      if (typeof params.accepted !== "boolean") throw new RpcFail("invalid_params", "accepted: expected a boolean");
      const { displayUnits } = params;
      if (displayUnits !== undefined && (!isObject(displayUnits) || !Object.values(displayUnits).every((u) => typeof u === "string"))) {
        throw new RpcFail("invalid_params", "displayUnits: expected an object of strings");
      }
      const declined = params.declined;
      if (declined !== undefined && !(HOST_DECLINES as readonly unknown[]).includes(declined)) throw new RpcFail("invalid_params", "declined: not a known reason");
      const answer = { requestId, accepted: params.accepted, ...(declined === undefined ? {} : { declined: declined as HostDecline }), ...(displayUnits === undefined ? {} : { displayUnits: displayUnits as Record<string, string> }) };
      if (!this.hostChannel.respond(answer)) throw new RpcFail("not_found", `no pending host request ${requestId}`);
      return {};
    },

    "test.call": async (_c, params) => {
      const hooks = this.broker.hookOps();
      if (hooks.length === 0) throw new RpcFail("hooks_disabled", "test hooks need RW_TEST_HOOKS=1");
      const p = this.hostOf(params);
      const op = params.op;
      if (typeof op !== "string" || !(TEST_HOOK_OPS as readonly string[]).includes(op)) throw new RpcFail("invalid_params", "op: not a test hook");
      if (!(hooks as readonly string[]).includes(op)) throw new RpcFail("hooks_disabled", `${op} needs RW_TEST_HOOKS=1; this server serves ${hooks.join(", ")} alone`);
      if (!isObject(params.args)) throw new RpcFail("invalid_params", "args: expected an object");
      const r = await this.requestBroker(p.info.projectId, op as BrokerOp, params.args as never, null);
      if (!r.ok) throw new RpcFail(r.error.code === "no_host" ? "not_found" : "internal", `${r.error.code}: ${r.error.message}`);
      return r.result as JsonObject;
    },
  };
}
