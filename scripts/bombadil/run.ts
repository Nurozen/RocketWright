/**
 * One Bombadil run against the Electron app (`make bombadil`,
 * `make bombadil-replay TRACE=<trace.bin>`).
 *
 * Starts the normal desktop window with `--remote-debugging-port` and attaches
 * `bombadil browser test-external`. `--create-target` stays off: Bombadil
 * drives the window Electron already opened, and it attaches to the first
 * page target, so this waits until that target is the RocketWright page.
 * The hidden measure path is not used; it attaches its own debugger and holds
 * the only CDP client Electron allows on a webContents.
 *
 * `TIME_LIMIT` (default `1m`) is Bombadil's `--time-limit` (`45s`, `1m`, `2h`).
 * `REPRODUCE=<trace>` replays that trace instead of exploring; Bombadil does
 * not accept a time limit with it. `BOMBADIL_SPEC` swaps the specification.
 *
 * Exit codes of this script (`RunResult.outcome`). GNU Make reports any failed
 * recipe as 2, so through `make` read the last `bombadil:` line or
 * `result.json` instead:
 *   0 clean      the limit passed, or the replay finished, with no violation
 *   1 harness    Bombadil or the runner failed; says nothing about the app
 *   2 violation  a property in the specification failed
 *   3 app-died   Electron exited or a renderer crashed while Bombadil ran
 *
 * Everything for one run is in `$RUN_DIR` (a fresh directory under `/tmp`):
 * `trace.bin`, `bombadil.log`, `electron.log`, `result.json`.
 */
import { type ChildProcess, spawn } from "node:child_process";
import { createWriteStream, mkdtempSync, mkdirSync, readFileSync, writeFileSync, type WriteStream } from "node:fs";
import { createServer } from "node:net";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const REPO_ROOT = resolve(fileURLToPath(new URL(".", import.meta.url)), "../..");
const DESKTOP_DIR = join(REPO_ROOT, "app/apps/desktop");
const ELECTRON = join(DESKTOP_DIR, "node_modules/.bin/electron");
const BOMBADIL = join(REPO_ROOT, "app/node_modules/.bin/bombadil");
const DEFAULT_SPEC = join(REPO_ROOT, "app/bombadil/specification.ts");
const WINDOW = { width: "1536", height: "1024" };
/** A replay has no time limit of its own; this bounds one that hangs. */
const REPLAY_BUDGET_MS = 30 * 60_000;

export type Outcome = "clean" | "harness" | "violation" | "app-died";

export const EXIT_CODE: Record<Outcome, number> = { clean: 0, harness: 1, violation: 2, "app-died": 3 };

export interface RunOptions {
  /** Bombadil `--time-limit`. Ignored when `reproduce` is set. */
  timeLimit?: string;
  /** Replay this trace instead of exploring. */
  reproduce?: string;
  /** Specification file; defaults to `app/bombadil/specification.ts`. */
  spec?: string;
  /** Sidecar binary; defaults to `$RW_SIDECAR_BIN`. */
  sidecar?: string;
  /** Upper bound for a replay, when the caller has a deadline. Default 30 minutes. */
  replayBudgetMs?: number;
}

export interface RunResult {
  outcome: Outcome;
  code: number;
  /** One line a person can read: which property, or how the app died. */
  detail: string;
  /** Names of the violated properties, parsed from Bombadil's output. */
  properties: string[];
  mode: "explore" | "replay";
  timeLimit: string | null;
  reproduce: string | null;
  runDir: string;
  trace: string;
  bombadilLog: string;
  electronLog: string;
  durationMs: number;
  /** SIGINT or SIGTERM stopped the run. Its outcome says nothing about the app. */
  interrupted: boolean;
}

interface DebugTarget {
  type: string;
  url: string;
  title: string;
}

export function limitMs(raw: string): number {
  const match = /^(\d+)(s|m|h|d)$/.exec(raw);
  if (match === null) throw new Error(`TIME_LIMIT must look like 45s, 1m, or 2h, got ${JSON.stringify(raw)}`);
  const n = Number(match[1]);
  const unit = match[2];
  if (n === 0) throw new Error("TIME_LIMIT must be at least 1s");
  return n * (unit === "s" ? 1000 : unit === "m" ? 60_000 : unit === "h" ? 3_600_000 : 86_400_000);
}

/**
 * Property names from Bombadil's log. Each failed property prints
 * `<export name> was violated:` and then why.
 */
export function violatedProperties(log: string): string[] {
  // eslint-disable-next-line no-control-regex
  const plain = log.replace(/\u001B\[[0-9;]*m/g, "");
  const found: string[] = [];
  for (const match of plain.matchAll(/^\s*([A-Za-z_$][\w$]*) was violated:/gm)) {
    if (match[1] !== undefined && !found.includes(match[1])) found.push(match[1]);
  }
  return found;
}

function freePort(): Promise<number> {
  return new Promise((resolvePort, reject) => {
    const server = createServer();
    server.once("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      if (address === null || typeof address === "string") {
        reject(new Error("no port"));
        return;
      }
      const { port } = address;
      server.close(() => resolvePort(port));
    });
  });
}

function isHttpPage(target: DebugTarget): boolean {
  return target.type === "page" && (target.url.startsWith("http://") || target.url.startsWith("https://"));
}

async function listTargets(port: number): Promise<DebugTarget[]> {
  const response = await fetch(`http://127.0.0.1:${port}/json/list`);
  if (!response.ok) throw new Error(`debugger list HTTP ${response.status}`);
  return (await response.json()) as DebugTarget[];
}

function isAlive(child: ChildProcess): boolean {
  return child.exitCode === null && child.signalCode === null;
}

function exitReason(child: ChildProcess): string {
  return child.exitCode !== null ? `exit code ${child.exitCode}` : `signal ${child.signalCode ?? "unknown"}`;
}

/** Bombadil attaches to the first page. Refuse to start on any other one. */
async function waitForAppPage(port: number, child: ChildProcess, spawnError: () => Error | null): Promise<string> {
  const deadline = Date.now() + 90_000;
  let last = "no targets yet";
  while (Date.now() < deadline) {
    const err = spawnError();
    if (err !== null) throw new Error(`Electron failed to start: ${err.message}`);
    if (!isAlive(child)) throw new Error(`Electron exited (${exitReason(child)}) before the page was ready`);
    try {
      const targets = await listTargets(port);
      const pages = targets.filter(isHttpPage);
      const first = pages[0];
      if (first !== undefined && first.url.startsWith("http://127.0.0.1") && first.title.includes("RocketWright")) {
        const listed = pages.map((page) => `${page.title} ${page.url}`).join("\n  ");
        process.stdout.write(`bombadil: page ${first.url}\n  ${listed}\n`);
        return new URL(first.url).origin;
      }
      last = pages.map((page) => `${JSON.stringify(page.title)} ${page.url}`).join("; ") || "no http page yet";
    } catch {
      // The port is not accepting connections until Electron finishes launching.
    }
    await new Promise((resolveWait) => setTimeout(resolveWait, 250));
  }
  throw new Error(`RocketWright was not the first page target within 90s (${last})`);
}

/**
 * Resolves when a renderer crashes. Electron keeps running after its page
 * dies, and Bombadil then stalls or errors, so the runner asks the browser
 * target itself. Discovery does not attach to the page, so Bombadil keeps its
 * session. Never resolves if the socket cannot be opened.
 */
function rendererCrash(port: number): { crashed: Promise<string>; close: () => void } {
  let socket: WebSocket | null = null;
  let closed = false;
  const crashed = new Promise<string>((resolveCrash) => {
    void (async () => {
      try {
        const response = await fetch(`http://127.0.0.1:${port}/json/version`);
        const version = (await response.json()) as { webSocketDebuggerUrl?: string };
        if (version.webSocketDebuggerUrl === undefined || closed) return;
        socket = new WebSocket(version.webSocketDebuggerUrl);
        socket.addEventListener("open", () => {
          socket?.send(JSON.stringify({ id: 1, method: "Target.setDiscoverTargets", params: { discover: true } }));
        });
        socket.addEventListener("message", (event) => {
          if (typeof event.data !== "string") return;
          const message = JSON.parse(event.data) as {
            method?: string;
            params?: { status?: string; errorCode?: number };
          };
          if (message.method === "Target.targetCrashed") {
            resolveCrash(
              `renderer crashed (${message.params?.status ?? "unknown"}, code ${message.params?.errorCode ?? "?"})`,
            );
          }
        });
        socket.addEventListener("error", () => {
          // Crash detection is best effort; Electron's own exit is still watched.
        });
      } catch {
        // Same.
      }
    })();
  });
  return {
    crashed,
    close: () => {
      closed = true;
      try {
        socket?.close();
      } catch {
        // Already closed.
      }
    },
  };
}

function stop(child: ChildProcess, signal: NodeJS.Signals = "SIGTERM"): void {
  const pid = child.pid;
  if (pid === undefined || !isAlive(child)) return;
  try {
    process.kill(-pid, signal);
  } catch {
    try {
      child.kill(signal);
    } catch {
      // Already gone.
    }
  }
}

/** `close` comes after `exit`, once both pipes have delivered their last bytes. */
const pipesClosed = new WeakMap<ChildProcess, Promise<void>>();

function runChild(command: string, args: string[], cwd: string, env: NodeJS.ProcessEnv, log: WriteStream): ChildProcess {
  const child = spawn(command, args, { cwd, env, detached: true, stdio: ["ignore", "pipe", "pipe"] });
  const tee = (out: NodeJS.WriteStream) => (chunk: Buffer) => {
    out.write(chunk);
    if (!log.writableEnded) log.write(chunk);
  };
  child.stdout?.on("data", tee(process.stdout));
  child.stderr?.on("data", tee(process.stderr));
  pipesClosed.set(
    child,
    new Promise((resolveClose) => {
      child.once("close", () => resolveClose());
      child.once("error", () => resolveClose());
    }),
  );
  return child;
}

function exited(child: ChildProcess): Promise<number> {
  if (child.exitCode !== null) return Promise.resolve(child.exitCode);
  if (child.signalCode !== null) return Promise.resolve(1);
  return new Promise((resolveExit, reject) => {
    child.once("error", reject);
    child.once("exit", (code) => resolveExit(code ?? 1));
  });
}

function closeLog(log: WriteStream): Promise<void> {
  return new Promise((resolveClose) => log.end(() => resolveClose()));
}

type Ended =
  | { by: "bombadil"; code: number }
  | { by: "electron" }
  | { by: "renderer"; detail: string }
  | { by: "timeout" };

export async function runOnce(options: RunOptions = {}): Promise<RunResult> {
  const reproduce = options.reproduce ?? null;
  const timeLimit = reproduce === null ? (options.timeLimit ?? "1m") : null;
  const budget = timeLimit === null ? (options.replayBudgetMs ?? REPLAY_BUDGET_MS) : limitMs(timeLimit) + 60_000;
  const spec = options.spec ?? DEFAULT_SPEC;
  const sidecar = options.sidecar ?? process.env.RW_SIDECAR_BIN;
  if (sidecar === undefined || sidecar === "") throw new Error("RW_SIDECAR_BIN is not set (make bombadil sets it)");

  const started = Date.now();
  const runDir = mkdtempSync("/tmp/rw-bombadil.");
  const trace = join(runDir, "trace.bin");
  const bombadilLogPath = join(runDir, "bombadil.log");
  const electronLogPath = join(runDir, "electron.log");
  for (const dir of ["user-data", "documents", "lecturn-home", "lecturn-base"]) mkdirSync(join(runDir, dir));
  const bombadilLog = createWriteStream(bombadilLogPath);
  const electronLog = createWriteStream(electronLogPath);

  // Each run gets its own Lecturn dirs. A campaign runs many in one process,
  // and a replay must not start from the state the failing run left behind.
  const env: NodeJS.ProcessEnv = { ...process.env };
  delete env.ELECTRON_RUN_AS_NODE;
  env.RW_SIDECAR_BIN = sidecar;
  env.RW_USER_DATA_DIR = join(runDir, "user-data");
  env.RW_DOCUMENTS_DIR = join(runDir, "documents");
  env.LECTURN_HOME = join(runDir, "lecturn-home");
  env.RW_LECTURN_BASE_DIR = join(runDir, "lecturn-base");

  const port = await freePort();
  process.stdout.write(`bombadil: debugger http://127.0.0.1:${port}\n`);
  process.stdout.write(`bombadil: run dir ${runDir}\n`);
  process.stdout.write(`bombadil: trace ${trace}\n`);

  const electron = runChild(
    ELECTRON,
    [
      `--remote-debugging-port=${port}`,
      "src/main.ts",
      "-ApplePersistenceIgnoreState",
      "YES",
      "--dev-project",
      "--width",
      WINDOW.width,
      "--height",
      WINDOW.height,
    ],
    DESKTOP_DIR,
    env,
    electronLog,
  );
  let electronSpawnError: Error | null = null;
  electron.once("error", (err) => {
    electronSpawnError = err;
  });

  let bombadil: ChildProcess | null = null;
  let crashWatch: { crashed: Promise<string>; close: () => void } | null = null;
  const shutdown = (signal: NodeJS.Signals = "SIGTERM"): void => {
    if (bombadil !== null) stop(bombadil, signal);
    stop(electron, signal);
  };
  let interrupted = false;
  const onSignal = (): void => {
    interrupted = true;
    shutdown("SIGTERM");
  };
  process.once("SIGINT", onSignal);
  process.once("SIGTERM", onSignal);

  let budgetTimer: ReturnType<typeof setTimeout> | null = null;
  let outcome: Outcome = "harness";
  let detail = "";
  try {
    const origin = await waitForAppPage(port, electron, () => electronSpawnError);
    crashWatch = rendererCrash(port);
    const mode = reproduce === null ? ["--time-limit", timeLimit ?? "1m", "--exit-on-violation"] : ["--reproduce", reproduce];
    bombadil = runChild(
      BOMBADIL,
      [
        "browser",
        "test-external",
        "--remote-debugger",
        `http://127.0.0.1:${port}`,
        ...mode,
        "--width",
        WINDOW.width,
        "--height",
        WINDOW.height,
        "--output-path",
        trace,
        origin,
        spec,
      ],
      REPO_ROOT,
      env,
      bombadilLog,
    );
    const running = bombadil;
    const ended = await Promise.race<Ended>([
      exited(running).then((code) => ({ by: "bombadil", code })),
      exited(electron).then(() => ({ by: "electron" })),
      crashWatch.crashed.then((crash) => ({ by: "renderer", detail: crash })),
      new Promise<Ended>((resolveTimeout) => {
        budgetTimer = setTimeout(() => resolveTimeout({ by: "timeout" }), budget);
      }),
    ]);
    let crash: string | null = ended.by === "renderer" ? ended.detail : null;
    if (ended.by === "bombadil" && ended.code !== 0 && ended.code !== 2) {
      // Bombadil loses its connection the moment the page or Electron dies, and
      // can exit before either report lands. Give them a moment.
      crash = await Promise.race([
        crashWatch.crashed,
        exited(electron).then(() => null),
        new Promise<null>((resolveWait) => setTimeout(() => resolveWait(null), 2_000)),
      ]);
    }
    if (interrupted) {
      detail = "interrupted by a signal";
    } else if (crash !== null) {
      outcome = "app-died";
      detail = crash;
    } else if (ended.by === "electron" || (ended.by === "bombadil" && ended.code !== 2 && !isAlive(electron))) {
      outcome = "app-died";
      detail = `Electron exited (${exitReason(electron)}) while Bombadil was running`;
    } else if (ended.by === "timeout") {
      detail = reproduce === null ? "timed out past TIME_LIMIT" : "the replay ran out of time";
    } else if (ended.by !== "bombadil") {
      detail = "the run ended without a result";
    } else if (ended.code === 0) {
      outcome = "clean";
      detail = reproduce === null ? `no violation in ${timeLimit}` : "the replay finished with no violation";
    } else if (ended.code === 2) {
      outcome = "violation";
    } else {
      detail = `Bombadil exited ${ended.code}`;
    }
  } catch (error) {
    detail = error instanceof Error ? error.message : String(error);
  } finally {
    if (budgetTimer !== null) clearTimeout(budgetTimer);
    crashWatch?.close();
    process.off("SIGINT", onSignal);
    process.off("SIGTERM", onSignal);
    shutdown("SIGTERM");
    const children = bombadil === null ? [electron] : [electron, bombadil];
    const drained = Promise.all(
      children.map((child) => (child.pid === undefined ? Promise.resolve() : (pipesClosed.get(child) ?? Promise.resolve()))),
    );
    const within = (ms: number): Promise<void> => new Promise((resolveWait) => setTimeout(resolveWait, ms));
    await Promise.race([drained, within(5_000)]);
    shutdown("SIGKILL");
    // The logs are read next, so wait for the pipes, not only for the exits.
    await Promise.race([drained, within(5_000)]);
    await Promise.all([closeLog(bombadilLog), closeLog(electronLog)]);
  }
  if (interrupted) outcome = "harness";

  const log = readFileSync(bombadilLogPath, "utf8");
  let properties: string[] = [];
  if (outcome === "violation") {
    properties = violatedProperties(log);
    detail = properties.length > 0 ? `property failed: ${properties.join(", ")}` : "a property failed";
  } else if (outcome === "harness") {
    const last = log.trim().split("\n").filter((line) => /error/i.test(line)).pop();
    if (last !== undefined) detail = `${detail}: ${last.trim()}`;
  }

  const result: RunResult = {
    outcome,
    code: EXIT_CODE[outcome],
    detail,
    properties,
    mode: reproduce === null ? "explore" : "replay",
    timeLimit,
    reproduce,
    runDir,
    trace,
    bombadilLog: bombadilLogPath,
    electronLog: electronLogPath,
    durationMs: Date.now() - started,
    interrupted,
  };
  writeFileSync(join(runDir, "result.json"), `${JSON.stringify(result, null, 2)}\n`);
  process.stdout.write(`bombadil: ${outcome} (exit ${result.code}): ${detail}\n`);
  if (outcome === "violation" || outcome === "app-died") {
    process.stdout.write(`bombadil: replay with: make bombadil-replay TRACE=${trace}\n`);
  }
  return result;
}

if (process.argv[1] !== undefined && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const reproduce = process.env.REPRODUCE;
  const spec = process.env.BOMBADIL_SPEC;
  runOnce({
    ...(process.env.TIME_LIMIT !== undefined && process.env.TIME_LIMIT !== "" ? { timeLimit: process.env.TIME_LIMIT } : {}),
    ...(reproduce !== undefined && reproduce !== "" ? { reproduce: resolve(reproduce) } : {}),
    ...(spec !== undefined && spec !== "" ? { spec: resolve(spec) } : {}),
  }).then(
    (result) => process.exit(result.code),
    (error: unknown) => {
      process.stderr.write(`${error instanceof Error ? (error.stack ?? error.message) : String(error)}\n`);
      process.exit(1);
    },
  );
}
