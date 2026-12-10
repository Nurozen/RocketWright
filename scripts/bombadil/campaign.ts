/**
 * One night of Bombadil runs (`make bombadil-campaign`), and the state that
 * outlives it. docs/dev/bombadil-campaign.md has the contract.
 *
 *   campaign.ts run [--stop HH:MM] [--max-runs N] [--spec FILE] [--class ui|engine]
 *   campaign.ts record-fix --signature S [--thread LINK] [--pr URL]
 *   campaign.ts status [--max-age-hours N] [--notify]
 *
 * State lives in `$RW_BOMBADIL_STATE` (or `--state DIR`): `state.json`,
 * `last-result.json`, and `evidence/<night>-<n>/` for every finding. Nothing
 * a fix thread needs stays under `/tmp`.
 *
 * `run` exits 0 when the night ran, whatever it found: the verdict is the JSON
 * in `last-result.json`, printed last. It exits 1 only when it could not run.
 */
import { execFileSync, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import {
  type Action,
  adoptOpenFix,
  canStart,
  classifyDiff,
  clockToday,
  decideAction,
  type DiffClass,
  emptyState,
  type Finding,
  fixBrief,
  hoursSinceLastNight,
  judge,
  type Judgment,
  nextToFix,
  nightHealth,
  plannedRuns,
  recordFix,
  recordNight,
  recordSighting,
  REPLAY_ATTEMPTS,
  type RunNote,
  settleFix,
  signatureOf,
  type State,
} from "./campaign-lib.ts";
import { limitMs, runOnce, type RunResult } from "./run.ts";

const REPO_ROOT = resolve(fileURLToPath(new URL(".", import.meta.url)), "../..");
/** Evidence of flakes and closed findings beyond this many is deleted. */
const SETTLED_EVIDENCE_KEPT = 5;

interface Flags {
  command: string;
  values: Map<string, string>;
  switches: Set<string>;
}

function parseFlags(argv: readonly string[]): Flags {
  const [command = "run", ...rest] = argv;
  const values = new Map<string, string>();
  const switches = new Set<string>();
  for (let i = 0; i < rest.length; i += 1) {
    const arg = rest[i];
    if (arg === undefined || !arg.startsWith("--")) throw new Error(`unexpected argument ${JSON.stringify(arg)}`);
    const next = rest[i + 1];
    if (next === undefined || next.startsWith("--")) {
      switches.add(arg.slice(2));
    } else {
      values.set(arg.slice(2), next);
      i += 1;
    }
  }
  return { command, values, switches };
}

function stateDir(flags: Flags): string {
  const dir = flags.values.get("state") ?? process.env.RW_BOMBADIL_STATE;
  if (dir === undefined || dir === "") throw new Error("set RW_BOMBADIL_STATE (or pass --state DIR)");
  mkdirSync(join(dir, "evidence"), { recursive: true });
  return resolve(dir);
}

function loadState(dir: string): State {
  const file = join(dir, "state.json");
  if (!existsSync(file)) return emptyState();
  const state = JSON.parse(readFileSync(file, "utf8")) as State;
  if (state.version !== 1) throw new Error(`${file} has version ${String(state.version)}, expected 1`);
  return state;
}

function writeJson(file: string, value: unknown): void {
  const tmp = `${file}.${process.pid}.tmp`;
  writeFileSync(tmp, `${JSON.stringify(value, null, 2)}\n`);
  renameSync(tmp, file);
}

/** One writer of `state.json` at a time: a night saving, or `record-fix`. */
function withStateLock<T>(dir: string, update: () => T): T {
  const lock = join(dir, "state.lock");
  const deadline = Date.now() + 30_000;
  for (;;) {
    try {
      mkdirSync(lock);
      break;
    } catch {
      if (Date.now() > deadline) throw new Error(`${lock} is held; remove it if no campaign command is running`);
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 100);
    }
  }
  try {
    return update();
  } finally {
    rmSync(lock, { recursive: true, force: true });
  }
}

function git(args: readonly string[]): string | null {
  try {
    return execFileSync("git", args, { cwd: REPO_ROOT, encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
  } catch {
    return null;
  }
}

/** MERGED or CLOSED frees the fix slot. Anything else, or no answer, keeps it. */
function pullRequestState(url: string): "MERGED" | "CLOSED" | "OPEN" | "unknown" {
  const result = spawnSync("gh", ["pr", "view", url, "--json", "state", "--jq", ".state"], { encoding: "utf8" });
  const state = result.status === 0 ? result.stdout.trim() : "";
  return state === "MERGED" || state === "CLOSED" || state === "OPEN" ? state : "unknown";
}

function note(result: RunResult): RunNote {
  return {
    mode: result.mode,
    timeLimit: result.timeLimit,
    outcome: result.outcome,
    code: result.code,
    detail: result.detail,
    runDir: result.runDir,
    durationMs: result.durationMs,
  };
}

function keepEvidence(dir: string, name: string, result: RunResult): string {
  const target = join(dir, "evidence", name);
  mkdirSync(target, { recursive: true });
  for (const file of ["trace.bin", "bombadil.log", "electron.log", "result.json"]) {
    const from = join(result.runDir, file);
    if (existsSync(from)) cpSync(from, join(target, file));
  }
  return target;
}

function pruneEvidence(dir: string, state: State): void {
  const live = new Set(
    state.findings.filter((finding) => finding.status === "confirmed" || finding.status === "handed").map((f) => f.evidence),
  );
  const settled = readdirSync(join(dir, "evidence"))
    .map((name) => join(dir, "evidence", name))
    .filter((path) => !live.has(path))
    .sort();
  for (const path of settled.slice(0, Math.max(0, settled.length - SETTLED_EVIDENCE_KEPT))) {
    rmSync(path, { recursive: true, force: true });
  }
}

interface Confirmation extends Judgment {
  replays: RunResult[];
}

function signatureOfRun(result: RunResult): string | null {
  if (result.outcome !== "violation" && result.outcome !== "app-died") return null;
  const log = existsSync(result.bombadilLog) ? readFileSync(result.bombadilLog, "utf8") : "";
  return signatureOf(result.outcome, result.properties, result.detail, log);
}

class Interrupted extends Error {}

/** A replay, bounded by the night's stop time. Null: there is no time left for one. */
type Replay = (trace: string) => Promise<RunResult | null>;

/** Replays until two fail with the original's signature, or the attempts or the night run out. */
async function confirm(original: RunResult, signature: string, trace: string, replay: Replay): Promise<Confirmation> {
  const kind = original.outcome === "violation" ? "violation" : "app-died";
  const replays: RunResult[] = [];
  let reproduced = 0;
  while (replays.length < REPLAY_ATTEMPTS && reproduced < 2) {
    const result = await replay(trace);
    if (result === null) break;
    replays.push(result);
    if (signatureOfRun(result) === signature) reproduced += 1;
  }
  return { ...judge(kind, original.properties, reproduced, replays.length), replays };
}

interface Verdict {
  action: Action;
  sha: string;
  diffClass: DiffClass;
  note: string;
  runs: RunNote[];
  /** Present when `action` is `launch-fix`. */
  fix: {
    signature: string;
    kind: string;
    properties: string[];
    detail: string;
    reproducible: boolean;
    evidence: string;
    brief: string;
  } | null;
  openFix: State["openFix"];
  waiting: string[];
  flakes: string[];
  state: string;
}

async function run(flags: Flags): Promise<number> {
  const dir = stateDir(flags);
  const state = loadState(dir);
  const startedAt = new Date();
  const timeLimit = process.env.TIME_LIMIT ?? "1m";
  const runMs = limitMs(timeLimit);
  const stopFlag = flags.values.get("stop");
  const stop = stopFlag === undefined ? null : clockToday(startedAt, stopFlag);
  const maxRunsFlag = flags.values.get("max-runs");
  const maxRuns = maxRunsFlag === undefined ? null : Number(maxRunsFlag);
  if (maxRuns !== null && (!Number.isInteger(maxRuns) || maxRuns < 1)) throw new Error("--max-runs must be a positive integer");
  const specFlag = flags.values.get("spec");
  const spec = specFlag === undefined ? undefined : resolve(specFlag);

  const sha = git(["rev-parse", "HEAD"]);
  if (sha === null) throw new Error("not a git checkout");
  const files =
    state.lastTestedSha === null ? null : (git(["diff", "--name-only", `${state.lastTestedSha}..HEAD`])?.split("\n") ?? null);
  const forced = flags.values.get("class");
  const diffClass: DiffClass =
    forced === "ui" || forced === "engine"
      ? forced
      : classifyDiff(state.lastTestedSha, sha, files === null ? null : files.filter((file) => file !== ""));
  process.stdout.write(`campaign: ${sha} diff class ${diffClass}, time limit ${timeLimit}\n`);

  const notes: string[] = [];
  if (state.openFix?.pr != null) {
    const prState = pullRequestState(state.openFix.pr);
    if (prState === "MERGED" || prState === "CLOSED") {
      notes.push(`fix ${state.openFix.pr} is ${prState.toLowerCase()}`);
      settleFix(state, prState);
    } else if (prState === "unknown") {
      notes.push(`could not read ${state.openFix.pr}; treating the fix as still open`);
    }
  }

  const explore = async (): Promise<RunResult> => {
    const result = await runOnce({ timeLimit, ...(spec === undefined ? {} : { spec }) });
    if (result.interrupted) throw new Interrupted("interrupted; nothing was recorded for this night");
    return result;
  };
  // A replay is short, but one that hangs must not carry the night past its stop time.
  const replay: Replay = async (trace) => {
    const left = stop === null ? null : stop.getTime() - Date.now();
    if (left !== null && left < 60_000) return null;
    const result = await runOnce({
      reproduce: trace,
      ...(spec === undefined ? {} : { spec }),
      ...(left === null ? {} : { replayBudgetMs: Math.min(left, 30 * 60_000) }),
    });
    if (result.interrupted) throw new Interrupted("interrupted; nothing was recorded for this night");
    return result;
  };
  const loadedOpenFix = state.openFix === null ? null : { ...state.openFix };

  const stamp = startedAt.toISOString().slice(0, 19).replace(/[-:]/g, "");
  const runs: RunNote[] = [];
  const flakes: string[] = [];
  const confirmedTonight = new Map<string, boolean>();
  let evidenceCount = 0;

  const sighting = async (result: RunResult): Promise<Finding> => {
    const kind = result.outcome === "violation" ? "violation" : "app-died";
    const signature = signatureOfRun(result) ?? "unknown";
    evidenceCount += 1;
    const kept = keepEvidence(dir, `${stamp}-${evidenceCount}`, result);
    const keptTrace = join(kept, "trace.bin");
    const prior = confirmedTonight.get(signature);
    const handed = state.findings.find((finding) => finding.signature === signature && finding.status === "handed");
    // A bug that is already with a fix, or was confirmed an hour ago, needs no more replays.
    const outcome: Confirmation =
      handed !== undefined
        ? { confirmed: true, reproducible: handed.reproducible, why: "already with a fix", replays: [] }
        : prior !== undefined
          ? { confirmed: true, reproducible: prior, why: "already confirmed tonight", replays: [] }
          : await confirm(result, signature, keptTrace, replay);
    runs.push(...outcome.replays.map(note));
    if (outcome.confirmed) confirmedTonight.set(signature, outcome.reproducible);
    else flakes.push(`${signature}: ${outcome.why} (${kept})`);
    process.stdout.write(`campaign: ${signature} ${outcome.confirmed ? "confirmed" : "flake"}: ${outcome.why}\n`);
    return recordSighting(state, {
      signature,
      kind,
      properties: result.properties,
      detail: result.detail,
      sha,
      at: new Date().toISOString(),
      evidence: kept,
      confirmed: outcome.confirmed,
      reproducible: outcome.reproducible,
    });
  };

  // A finding that waited behind another fix is checked against tonight's
  // commit when its trace replays. One known only from its logs stays queued.
  for (const waiting of state.findings.filter((finding) => finding.status === "confirmed" && finding.reproducible)) {
    const trace = join(waiting.evidence, "trace.bin");
    let outcome = existsSync(trace) ? "out of time" : "its trace is gone";
    let same = false;
    for (let i = 0; i < REPLAY_ATTEMPTS && existsSync(trace) && !same && outcome !== "clean"; i += 1) {
      const result = await replay(trace);
      if (result === null) break;
      runs.push(note(result));
      outcome = result.outcome;
      same = signatureOfRun(result) === waiting.signature;
    }
    if (same) {
      waiting.lastSha = sha;
      notes.push(`${waiting.signature} still replays on ${sha.slice(0, 7)}`);
    } else if (outcome === "clean") {
      waiting.status = "closed";
      notes.push(`${waiting.signature} replays clean on ${sha.slice(0, 7)}; closed`);
    } else if (outcome !== "out of time") {
      waiting.reproducible = false;
      notes.push(`${waiting.signature} no longer replays (${outcome}); kept on its logs`);
    }
  }

  const planned = plannedRuns(diffClass, maxRuns, stop !== null);
  let explored = 0;
  let harnessFailures = 0;
  let harnessFailed = false;
  while (explored < planned && nextToFix(state) === null) {
    if (!canStart(new Date(), runMs, stop)) {
      notes.push(`stopped at ${new Date().toTimeString().slice(0, 5)}: a ${timeLimit} run would pass ${stopFlag ?? ""}`);
      break;
    }
    const result = await explore();
    runs.push(note(result));
    if (result.outcome === "harness") {
      harnessFailures += 1;
      // One retry. Two in a row is the harness, not a flaky start.
      if (harnessFailures >= 2) {
        harnessFailed = true;
        notes.push(`the harness failed twice: ${result.detail}`);
        break;
      }
      continue;
    }
    harnessFailures = 0;
    explored += 1;
    if (result.outcome === "clean") continue;
    await sighting(result);
  }

  const finishedAt = new Date();
  const summary = (): string => notes.join("; ");
  const upToDate = planned === 0;
  if (upToDate) notes.push(`${sha.slice(0, 7)} was already tested; nothing new landed`);
  else if (explored === 0 && !harnessFailed) notes.push("no exploration run finished, so the tested commit did not advance");
  // The tested commit moves only once this commit was actually explored.
  const action = withStateLock(dir, () => {
    adoptOpenFix(state, loadedOpenFix, loadState(dir));
    const found = decideAction(state, harnessFailed);
    const decided = found === "none" && upToDate ? "up-to-date" : found;
    recordNight(
      state,
      {
        startedAt: startedAt.toISOString(),
        finishedAt: finishedAt.toISOString(),
        sha,
        diffClass,
        runs,
        action: decided,
        note: summary(),
      },
      explored > 0 && !harnessFailed,
    );
    pruneEvidence(dir, state);
    writeJson(join(dir, "state.json"), state);
    return decided;
  });
  const toFix = action === "launch-fix" ? nextToFix(state) : null;

  const verdict: Verdict = {
    action,
    sha,
    diffClass,
    note: summary(),
    runs,
    fix:
      toFix === null
        ? null
        : {
            signature: toFix.signature,
            kind: toFix.kind,
            properties: toFix.properties,
            detail: toFix.detail,
            reproducible: toFix.reproducible,
            evidence: toFix.evidence,
            brief: fixBrief(toFix, sha),
          },
    openFix: state.openFix,
    waiting: state.findings.filter((finding) => finding.status === "confirmed").map((finding) => finding.signature),
    flakes,
    state: join(dir, "state.json"),
  };
  writeJson(join(dir, "last-result.json"), verdict);
  process.stdout.write(`campaign: verdict ${join(dir, "last-result.json")}\n${JSON.stringify(verdict, null, 2)}\n`);
  return 0;
}

function recordFixCommand(flags: Flags): number {
  const dir = stateDir(flags);
  const signature = flags.values.get("signature");
  if (signature === undefined) throw new Error("record-fix needs --signature");
  const open = withStateLock(dir, () => {
    const state = loadState(dir);
    const recorded = recordFix(
      state,
      signature,
      flags.values.get("thread") ?? null,
      flags.values.get("pr") ?? null,
      new Date().toISOString(),
    );
    writeJson(join(dir, "state.json"), state);
    return recorded;
  });
  process.stdout.write(`${JSON.stringify(open, null, 2)}\n`);
  return 0;
}

/** Exits 1 unless a night finished within `--max-age-hours` (default 26) and explored. */
function status(flags: Flags): number {
  const dir = stateDir(flags);
  const state = loadState(dir);
  const maxAge = Number(flags.values.get("max-age-hours") ?? "26");
  const now = new Date();
  const health = nightHealth(state, now, maxAge);
  const age = hoursSinceLastNight(state, now);
  const last = state.nights.at(-1);
  const line =
    last === undefined
      ? "no Bombadil night has run"
      : `last night finished ${age?.toFixed(1)}h ago on ${last.sha.slice(0, 7)}: ${last.action}${last.note === "" ? "" : ` (${last.note})`}`;
  process.stdout.write(
    `${JSON.stringify(
      {
        ok: health === "ok",
        health,
        summary: line,
        lastTestedSha: state.lastTestedSha,
        openFix: state.openFix,
        findings: state.findings.map((finding) => ({
          signature: finding.signature,
          status: finding.status,
          sightings: finding.sightings,
          detail: finding.detail,
        })),
      },
      null,
      2,
    )}\n`,
  );
  if (health !== "ok" && flags.switches.has("notify") && process.platform === "darwin") {
    const lead = { stale: "Bombadil did not run", "harness-failure": "Bombadil harness failed", idle: "Bombadil ran but tested nothing" };
    spawnSync("osascript", ["-e", `display notification ${JSON.stringify(`${lead[health]}: ${line}`)} with title "RocketWright Bombadil"`]);
  }
  return health === "ok" ? 0 : 1;
}

async function main(): Promise<number> {
  const flags = parseFlags(process.argv.slice(2));
  if (flags.command === "run") return run(flags);
  if (flags.command === "record-fix") return recordFixCommand(flags);
  if (flags.command === "status") return status(flags);
  throw new Error(`unknown command ${JSON.stringify(flags.command)} (run, record-fix, status)`);
}

main().then(
  (code) => process.exit(code),
  (error: unknown) => {
    process.stderr.write(`campaign: ${error instanceof Error ? error.message : String(error)}\n`);
    process.exit(error instanceof Interrupted ? 130 : 1);
  },
);
