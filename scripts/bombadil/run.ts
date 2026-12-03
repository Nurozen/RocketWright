/**
 * One Bombadil run against the Electron app (`make bombadil`).
 *
 * Starts the normal desktop window with `--remote-debugging-port` and attaches
 * `bombadil browser test-external`. `--create-target` stays off: Bombadil
 * drives the window Electron already opened, and it attaches to the first
 * page target, so this waits until that target is the RocketWright page.
 * The hidden measure path is not used; it attaches its own debugger and holds
 * the only CDP client Electron allows on a webContents.
 *
 * `TIME_LIMIT` (default `1m`) is Bombadil's `--time-limit` (`45s`, `1m`, `2h`).
 * Exit 0: the limit passed with no violation. Exit 2: a property failed.
 * Trace: `$RUN_DIR/trace.bin` (a fresh directory under `/tmp`).
 */
import { type ChildProcess, spawn } from "node:child_process";
import { mkdtempSync, mkdirSync } from "node:fs";
import { createServer } from "node:net";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const REPO_ROOT = resolve(fileURLToPath(new URL(".", import.meta.url)), "../..");
const DESKTOP_DIR = join(REPO_ROOT, "app/apps/desktop");
const ELECTRON = join(DESKTOP_DIR, "node_modules/.bin/electron");
const BOMBADIL = join(REPO_ROOT, "app/node_modules/.bin/bombadil");
const SPEC = join(REPO_ROOT, "app/bombadil/specification.ts");
const WINDOW = { width: "1536", height: "1024" };

interface DebugTarget {
  type: string;
  url: string;
  title: string;
}

function limitMs(raw: string): number {
  const match = /^(\d+)(s|m|h|d)$/.exec(raw);
  if (match === null) throw new Error(`TIME_LIMIT must look like 45s, 1m, or 2h, got ${JSON.stringify(raw)}`);
  const n = Number(match[1]);
  const unit = match[2];
  if (n === 0) throw new Error("TIME_LIMIT must be at least 1s");
  return n * (unit === "s" ? 1000 : unit === "m" ? 60_000 : unit === "h" ? 3_600_000 : 86_400_000);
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

/** Bombadil attaches to the first page. Refuse to start on any other one. */
async function waitForAppPage(port: number, child: ChildProcess, spawnError: () => Error | null): Promise<string> {
  const deadline = Date.now() + 90_000;
  let last = "no targets yet";
  while (Date.now() < deadline) {
    const err = spawnError();
    if (err !== null) throw new Error(`Electron failed to start: ${err.message}`);
    if (!isAlive(child)) {
      const reason = child.exitCode !== null ? String(child.exitCode) : `signal ${child.signalCode ?? "unknown"}`;
      throw new Error(`Electron exited (${reason}) before the page was ready`);
    }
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

function runChild(command: string, args: string[], cwd: string, env: NodeJS.ProcessEnv): ChildProcess {
  const child = spawn(command, args, { cwd, env, detached: true, stdio: ["ignore", "pipe", "pipe"] });
  child.stdout?.on("data", (chunk: Buffer) => process.stdout.write(chunk));
  child.stderr?.on("data", (chunk: Buffer) => process.stderr.write(chunk));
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

async function main(): Promise<number> {
  const timeLimit = process.env.TIME_LIMIT ?? "1m";
  const budget = limitMs(timeLimit);
  const sidecar = process.env.RW_SIDECAR_BIN;
  if (sidecar === undefined || sidecar === "") throw new Error("RW_SIDECAR_BIN is not set (make bombadil sets it)");

  const runDir = mkdtempSync("/tmp/rw-bombadil.");
  const trace = join(runDir, "trace.bin");
  mkdirSync(join(runDir, "user-data"));
  mkdirSync(join(runDir, "documents"));
  mkdirSync(join(runDir, "lecturn-home"));
  mkdirSync(join(runDir, "lecturn-base"));

  const env: NodeJS.ProcessEnv = { ...process.env };
  delete env.ELECTRON_RUN_AS_NODE;
  env.RW_SIDECAR_BIN = sidecar;
  env.RW_USER_DATA_DIR = join(runDir, "user-data");
  env.RW_DOCUMENTS_DIR = join(runDir, "documents");
  env.LECTURN_HOME ??= join(runDir, "lecturn-home");
  env.RW_LECTURN_BASE_DIR ??= join(runDir, "lecturn-base");

  const port = await freePort();
  process.stdout.write(`bombadil: debugger http://127.0.0.1:${port}\n`);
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
  );
  let electronSpawnError: Error | null = null;
  electron.once("error", (err) => {
    electronSpawnError = err;
  });

  let bombadil: ChildProcess | null = null;
  const shutdown = (signal: NodeJS.Signals = "SIGTERM"): void => {
    if (bombadil !== null) stop(bombadil, signal);
    stop(electron, signal);
  };
  const onSignal = (): void => shutdown("SIGTERM");
  process.once("SIGINT", onSignal);
  process.once("SIGTERM", onSignal);

  let budgetTimer: ReturnType<typeof setTimeout> | null = null;
  try {
    const origin = await waitForAppPage(port, electron, () => electronSpawnError);
    bombadil = runChild(
      BOMBADIL,
      [
        "browser",
        "test-external",
        "--remote-debugger",
        `http://127.0.0.1:${port}`,
        "--time-limit",
        timeLimit,
        "--exit-on-violation",
        "--width",
        WINDOW.width,
        "--height",
        WINDOW.height,
        "--output-path",
        trace,
        origin,
        SPEC,
      ],
      REPO_ROOT,
      env,
    );
    const code = await Promise.race([
      exited(bombadil),
      new Promise<number>((resolveTimeout) => {
        budgetTimer = setTimeout(() => resolveTimeout(-1), budget + 60_000);
      }),
    ]);
    if (code === -1) {
      process.stderr.write("bombadil: timed out past TIME_LIMIT\n");
      return 1;
    }
    if (code === 2) process.stdout.write(`bombadil: property violation; inspect with: bombadil browser inspect ${trace}\n`);
    return code;
  } finally {
    if (budgetTimer !== null) clearTimeout(budgetTimer);
    shutdown("SIGTERM");
    const waiters: Promise<number>[] = [];
    if (electronSpawnError === null) waiters.push(exited(electron).catch(() => 1));
    if (bombadil !== null) waiters.push(exited(bombadil).catch(() => 1));
    if (waiters.length > 0) {
      await Promise.race([Promise.all(waiters), new Promise((resolveWait) => setTimeout(resolveWait, 5_000))]);
    }
    shutdown("SIGKILL");
  }
}

main().then(
  (code) => process.exit(code),
  (error: unknown) => {
    process.stderr.write(`${error instanceof Error ? (error.stack ?? error.message) : String(error)}\n`);
    process.exit(1);
  },
);
