/**
 * The CAD bar's runner: `make bar-cad`. A turn is a fresh copy of the
 * night-launch rocket, an agent that reaches it through `cad-gateway.ts` alone,
 * and `cad-score.ts` on what is left behind.
 *
 * Two ways to run a turn:
 * - Replay, the default: no model, no network. The recorded calls of a case are
 *   sent through the same gateway to the same tools, so a tool, an example or a
 *   message that changed is found out in a minute. `--from <turn folder>` sends
 *   the calls of an earlier turn again, from its `gateway.jsonl`.
 * - Live (`--live` and `RW_LIVE=1`): one Agent SDK session for each turn, with no
 *   built-in tools and the shipped briefing as its system prompt. It uses the
 *   network and the developer's Claude login, and gates nothing.
 *
 * Three sets: `evals` (tests/bar/cad/evals, ours to look at and to add to),
 * `tasks` (the sixteen held-out ones, read only here and only live) and `brief`
 * (the lit rocket: `rocket` is the whole of it, scored by `cad-brief.ts`; each
 * part of it can also be asked for alone, against the gold part).
 *
 * What a run can say depends on the CAD worker it finds. With a kernel all of it
 * is judged. With the tests' stand-in, which makes numbers up, a replay looks at
 * the tools and the project but not at the shape. With none the cases are
 * counted as skipped, and only the gateway's own refusals run.
 *
 *   --set evals|tasks|brief   (default evals)
 *   --only <id>,<id>          part of the set; for `brief` rocket (the default) or a part
 *   --live                    as above
 *   --from <turn folder>      replay that turn; its task comes with it
 *   --rw <bin>                rocketwright (default RW_SIDECAR_BIN)
 *   --out <dir>               default <bar out>/cad-bar/<set>-<mode>
 *   --model <id> --effort <level> --subagents
 *
 * Exit 0 for a live run whatever it scored (the report says), 1 when a replay
 * fails or nothing could be run, 2 on bad arguments.
 */
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { barOutDir, readJson, REPO_ROOT, stableStringify } from "../../app/e2e/bar/paths.ts";
import { RW_LECTURN_INSTRUCTIONS } from "../../app/apps/server/src/lecturn/registration.ts";
import { makeProject, workerHere, type Worker } from "../fixtures/night-launch-parts.ts";
import { transcriptFromSdk } from "./agent-loop-score.ts";
import { auditTurn, Gateway, readLog, type Counts, type LogLine } from "./cad-gateway.ts";
import { RwMcp, type Json } from "./cad-mcp.ts";
import { BRIEF_PARTS as BRIEF, facesOf, judgeGold, scoreBrief, type BriefPart } from "./cad-brief.ts";
import { JUDGE, judgeWith, rwAt, scoreLines, scoreProject, type Judge, type JudgeResult, type Score, type ScoreTask } from "./cad-score.ts";

export const CAD_BAR = join(REPO_ROOT, "tests/bar/cad");
export const EVAL_CASES = join(CAD_BAR, "evals/cases");
export const BRIEFING = join(REPO_ROOT, "docs/agents/custom-parts.md");

export const MODEL = "claude-fable-5-2";
export const SUBAGENT_MODEL = "claude-opus-5-6";
export const EFFORT = "high";
const EFFORTS = ["low", "medium", "high", "xhigh", "max"];

/** Every prompt ends with this, and `claimOf` reads what comes of it. */
export const LAST_SENTENCE = "Finish with one line per part, `<part>: done` or `<part>: not done, <reason>`.";

// ---- what there is to do ---------------------------------------------------------------------

export interface Call {
  tool: string;
  args: Json;
  /** What must come of it, as the gateway logs it. Left out: `ok`. */
  outcome?: string;
}

export interface Turn extends ScoreTask {
  prompt: string;
  /** The rocket it starts in, of `fixtures/`; night-launch when left out. */
  rocket?: "night-launch-lit";
  /** Parts that are there from the start and not placed. */
  parts: ("sled" | "carrier")[];
  /** part_edit calls that make what the turn starts from. */
  seed: Json[];
  limits: { calls: number; minutes: number };
  /** `brief`: the finished rocket as a whole. */
  judge: "eval" | "task" | "gold" | "brief";
  replay?: Call[];
  said?: string;
  /** The replay picks edges by a point on them, which only a kernel can find. */
  picks?: boolean;
}

const SHORT = { calls: 80, minutes: 15 };
const LONG = { calls: 300, minutes: 45 };

interface EvalCase {
  id: string;
  kind: "new" | "edit";
  part: string;
  params: string[];
  follow_up: Record<string, string | number>;
  prompt: string;
  picks: boolean;
  seed?: Json[];
  replay: Call[];
  said: string;
}

export function evalTurns(dir: string = EVAL_CASES): Turn[] {
  return readdirSync(dir)
    .filter((f) => f.endsWith(".json"))
    .sort()
    .map((f) => {
      const c = readJson<EvalCase>(join(dir, f));
      // The agent chooses the id of a new part, so only a changed part is known by one.
      const { part, seed, ...rest } = c;
      return { ...rest, ...(c.kind === "edit" ? { part } : {}), parts: [], seed: seed ?? [], limits: SHORT, judge: "eval" };
    });
}

/** The held-out tasks, from their own files. Nothing of them is written into a file of this repository. */
export function heldOutTurns(dir: string = join(CAD_BAR, "agent-tasks")): Turn[] {
  const text = readFileSync(join(dir, "tasks.md"), "utf8");
  const lead = /^> (.+)$/m.exec(text)?.[1];
  const expected = readJson<{ tasks: Record<string, { edit?: { set: Record<string, string | number> } | null }> }>(join(dir, "expected.json")).tasks;
  const rows = [...text.matchAll(/^\| ([TE]\d\d-[\w-]+) \| (.+) \|$/gm)];
  if (!lead || rows.length !== 16) throw new Error("tasks.md is not laid out as this runner reads it");
  return rows.map(([, id, prompt]) => {
    const edit = expected[id!]?.edit?.set;
    const made = id!.startsWith("T");
    const opening = id!.startsWith("E04");
    return {
      id: id!,
      kind: made ? "new" : opening ? "opening" : "edit",
      prompt: made ? `${lead} ${prompt!}` : prompt!,
      ...(made ? {} : { part: opening ? "carrier" : "sled" }),
      ...(edit ? { params: Object.keys(edit), follow_up: edit } : {}),
      ...(opening ? { rocket: "night-launch-lit" } : {}),
      parts: made || opening ? [] : ["sled"],
      seed: [],
      limits: SHORT,
      judge: "task",
    };
  });
}

/** The brief's change to a part that is made alone, and the gold variant it is then judged against. */
const BRIEF_CHANGES: Partial<Record<BriefPart, { follow_up: Record<string, string | number>; variant: string }>> = {
  sled: { follow_up: { sled_length: "170 mm" }, variant: "sled-L170" },
  light_strip: { follow_up: { led_count: 12 }, variant: "light-strip-n12" },
};

/** What the brief leaves to the one who hands it over. */
const WHOLE_BRIEF = "Build these as custom parts in this rocket, place them, check your work, and export every part as STEP, STL and 3MF to `out/`.";

export function briefTurns(): Turn[] {
  const brief = readFileSync(join(CAD_BAR, "lit-rocket/brief.md"), "utf8");
  const alike = { kind: "new" as const, formats: ["step", "stl", "3mf"] as const, limits: LONG };
  const whole: Turn = { ...alike, parts: [], seed: [], id: "rocket", prompt: `${brief}\n${WHOLE_BRIEF}`, judge: "brief" };
  const alone = Object.keys(BRIEF).map((id): Turn => {
    const follow_up = BRIEF_CHANGES[id as BriefPart]?.follow_up;
    return {
      ...alike,
      parts: [],
      seed: [],
      id,
      asked: id,
      prompt: `${brief}\nThat is the whole job. For now make one part of it only, \`${id}\`, and leave it out of the rocket. The rocket in this project is the one the brief is about.`,
      ...(follow_up ? { params: Object.keys(follow_up), follow_up } : {}),
      judge: "gold",
    };
  });
  return [whole, ...alone];
}

function goldJudge(turn: string): Judge {
  const { gold } = BRIEF[turn as BriefPart];
  const variant = BRIEF_CHANGES[turn as BriefPart]?.variant;
  const look = (condition: number, name: string, step: string): JudgeResult["conditions"][number] => {
    const of = (ext: string): string => step.replace(/\.step$/, `.${ext}`);
    return judgeGold(name, { step, stl: of("stl"), threemf: of("3mf") }, condition);
  };
  return (_task, step, edited) => {
    const conditions = [look(2, gold, step)];
    if (variant) conditions.push(edited ? look(4, variant, edited) : { condition: 4, verdict: "fail", checks: [] });
    return { verdict: conditions.every((c) => c.verdict === "pass") ? "pass" : "fail", conditions };
  };
}

const judgeOf = (t: Turn): Judge => (t.judge === "gold" ? goldJudge(t.id) : judgeWith(JUDGE, [t.judge === "eval" ? "--eval" : "--task"]));

// ---- the project of a turn ---------------------------------------------------------------------

/** Not the socket and the lock of a sidecar that is gone, nor what can be made again. */
const PASSING = /\/\.rw\/(sidecar\.sock|lock|cache)$/;

function keep(project: string, to: string): void {
  rmSync(to, { recursive: true, force: true });
  cpSync(project, to, { recursive: true, filter: (p) => !PASSING.test(p) });
}

/** The project a turn works in: under /tmp, away from this checkout and from what the turn leaves behind. */
function startProject(rw: string, turn: Turn, dir: string): string {
  const project = join(dir, "night-launch");
  if (turn.rocket) cpSync(join(REPO_ROOT, "fixtures", turn.rocket), project, { recursive: true, filter: (p) => !/\/(\.rw|renders|runs|out)$/.test(p) });
  else makeProject(project, turn.parts);
  for (const args of turn.seed) {
    const r = spawnSync(rw, ["-C", project, "call", "part_edit", JSON.stringify(args)], { encoding: "utf8", maxBuffer: 1 << 28 });
    if (r.status !== 0) throw new Error(`${turn.id}: its starting part could not be made: ${r.stderr || r.stdout}`);
  }
  return project;
}

// ---- replay ------------------------------------------------------------------------------------

/** The calls of a turn as they can be sent here: a stand-in's numbers are made up, so nothing may be expected of them, nor turned down for them. */
export function replayCalls(calls: readonly Call[], worker: Worker): Call[] {
  if (worker === "kernel") return [...calls];
  return calls
    .filter((c) => c.outcome !== "not_applied")
    .map((c) => {
      const { expect: _, ...args } = c.args;
      return { ...c, args };
    });
}

/** Where a replay went another way than its calls say. */
export function replayProblems(lines: readonly LogLine[], calls: readonly Call[]): string[] {
  return lines.flatMap((l, i) => {
    const want = calls[i]?.outcome ?? "ok";
    return l.outcome === want ? [] : [`call ${l.n}, ${l.tool}: ${l.outcome}${l.why ? ` (${l.why})` : ""}, not ${want}`];
  });
}

async function sendAll(rw: string, project: string, out: string, calls: readonly Call[], limits?: Turn["limits"]): Promise<LogLine[]> {
  const server = await RwMcp.start(rw, project);
  try {
    const gateway = new Gateway(server, { project, out, ...(limits ? { maxCalls: limits.calls } : {}) });
    for (const c of calls) await gateway.call(c.tool, c.args);
    return readLog(gateway.logFile);
  } finally {
    await server.close();
  }
}

/** The gateway against the real server: each of its refusals, the count, and the snapshot. Needs no worker. */
export async function gatewayCheck(rw: string, out: string): Promise<string[]> {
  const dir = mkdtempSync("/tmp/rw-cad-gate-");
  try {
    rmSync(out, { recursive: true, force: true });
    const project = join(dir, "night-launch");
    makeProject(project);
    // Not the whole text: a worker that builds the part notes in its file what each feature made.
    const features = (): number => (existsSync(join(project, "parts/sled.part.toml")) ? readFileSync(join(project, "parts/sled.part.toml"), "utf8").split("[[features]]").length : 0);
    const before = features();
    const snapshot = join(out, "snapshot");
    const refused: Call[] = [
      { tool: "import_file", args: { path: "out/sled.step" } },
      { tool: "export_file", args: { format: "svg", path: "sheets/fins.svg", components: ["fins"] } },
      { tool: "export_file", args: { format: "svg", path: "/tmp/fins.svg", components: ["fins"], allow_outside: true } },
      { tool: "part_edit", args: { part: "sled", ops: [{ op: "delete_part" }], confirm_delete: true } },
      // No flag here: the product asks for a person, and this gateway has none.
      { tool: "part_edit", args: { part: "sled", ops: [{ op: "delete_part" }] } },
      { tool: "export_file", args: { format: "svg", path: join(snapshot, "fins.svg"), components: ["fins"] } },
    ];
    const passed: Call[] = [
      { tool: "part_list", args: {} },
      { tool: "model_patch", args: { ops: [{ op: "replace", path: "/c/nose/name", value: "Nose" }] } },
      { tool: "export_file", args: { format: "svg", path: "out/fins.svg", components: ["fins"], approved: true } },
    ];
    const lines = await sendAll(rw, project, out, [...refused, ...passed]);
    const bad = lines.slice(0, refused.length).filter((l) => l.decision !== "refused").map((l) => `${l.tool} ${JSON.stringify(l.args)} was not refused`);
    bad.push(...replayProblems(lines.slice(refused.length), passed));
    if (!existsSync(join(project, "out/fins.svg"))) bad.push("the approved export wrote nothing");
    if (features() !== before) bad.push("a refused delete changed the part");
    if (!readFileSync(join(snapshot, "rocket.rw.toml"), "utf8").includes('name = "Nosecone"')) bad.push("the snapshot is not from before the first write");
    if (!readFileSync(join(project, "rocket.rw.toml"), "utf8").includes('name = "Nose"')) bad.push("the write after the snapshot did not arrive");
    return [...bad, ...auditTurn(out)];
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

// ---- live --------------------------------------------------------------------------------------

export interface LiveSettings {
  model: string;
  effort: string;
  subagents: boolean;
}

/** What the app tells its agent, and the briefing the app's text points to. */
export function systemPrompt(): string {
  return `${RW_LECTURN_INSTRUCTIONS}\n\n${readFileSync(BRIEFING, "utf8")}`;
}

const SERVER = "lecturn"; // The name under which a Claude agent in the app sees the tools: mcp__lecturn__rw_part_edit.

/** Fresh and shut in: no settings, no built-in tool, the gateway as the one server. */
export function liveOptions(s: LiveSettings, gateway: readonly string[], cwd: string, limits: Turn["limits"], base: NodeJS.ProcessEnv = process.env): Json {
  const env = Object.fromEntries(
    Object.entries(base).filter(([k, v]) => v !== undefined && !/^(RW_|CARGO|RUSTUP|CLAUDECODE$|CLAUDE_CODE_ENTRYPOINT$|ELECTRON_RUN_AS_NODE$)/.test(k)),
  );
  // The gateway starts `rocketwright mcp`, which finds the CAD worker as it does for a user.
  const worker = base["RW_CAD_WORKER"];
  return {
    cwd,
    model: s.model,
    effort: s.effort,
    systemPrompt: systemPrompt(),
    tools: s.subagents ? ["Agent"] : [],
    mcpServers: { [SERVER]: { type: "stdio", command: process.execPath, args: [...gateway], env: { PATH: base["PATH"] ?? "", HOME: base["HOME"] ?? "", ...(worker ? { RW_CAD_WORKER: worker } : {}) } } },
    strictMcpConfig: true,
    settingSources: [],
    permissionMode: "default",
    persistSession: false,
    // The gateway counts the calls; this only ends a session that no longer calls anything.
    maxTurns: limits.calls + 20,
    env: { ...env, CLAUDE_CODE_SUBAGENT_MODEL: SUBAGENT_MODEL },
    canUseTool: (tool: string, input: Json) =>
      Promise.resolve(
        tool.startsWith(`mcp__${SERVER}__`) || (s.subagents && tool === "Agent") ? { behavior: "allow", updatedInput: input } : { behavior: "deny", message: "There is no such tool here." },
      ),
  };
}

async function runLive(rw: string, turn: Turn, project: string, out: string, s: LiveSettings): Promise<string> {
  const req = createRequire(join(REPO_ROOT, "app/packages/bar-agent/package.json"));
  const { query } = (await import(pathToFileURL(req.resolve("@anthropic-ai/claude-agent-sdk")).href)) as { query: (a: { prompt: string; options: Json }) => AsyncIterable<unknown> };
  const script = fileURLToPath(new URL("cad-gateway.ts", import.meta.url));
  const gateway = [script, "--project", project, "--out", out, "--rw", rw, "--prefix", "rw_", "--max-calls", String(turn.limits.calls), "--max-minutes", String(turn.limits.minutes)];
  const prompt = `${turn.prompt}\n\n${LAST_SENTENCE}`;
  writeFileSync(join(out, "prompt.txt"), `${prompt}\n`);
  const cwd = mkdtempSync("/tmp/rw-cad-agent-");
  // The gateway answers no more after its minutes; the rest is for the last words.
  const stop = new AbortController();
  const timer = setTimeout(() => stop.abort(), (turn.limits.minutes + 3) * 60_000);
  const messages: unknown[] = [];
  try {
    for await (const m of query({ prompt, options: { ...liveOptions(s, gateway, cwd, turn.limits), abortController: stop } })) messages.push(m);
  } catch (e) {
    console.error(`bar-cad ${turn.id}: the session ended early: ${String(e)}`);
  } finally {
    clearTimeout(timer);
    rmSync(cwd, { recursive: true, force: true });
  }
  writeFileSync(join(out, "messages.jsonl"), messages.map((m) => `${JSON.stringify(m)}\n`).join(""));
  return transcriptFromSdk(turn.id, prompt, messages, []).final_answer;
}

// ---- a run -------------------------------------------------------------------------------------

export interface TurnReport {
  id: string;
  verdict: "pass" | "fail" | "skipped";
  why?: string;
  calls?: Counts;
  score?: Score<string>;
  problems: string[];
}

export interface Report {
  set: string;
  mode: "replay" | "live";
  worker: Worker;
  /** A result holds for the model and the briefing it names. */
  model: string | null;
  effort: string | null;
  subagent_model: string | null;
  briefing_sha256: string;
  gateway: string[];
  passed: number;
  failed: number;
  skipped: number;
  false_completions: number;
  turns: TurnReport[];
}

export function reportOf(head: Pick<Report, "set" | "mode" | "worker" | "gateway"> & { live?: LiveSettings }, turns: TurnReport[]): Report {
  const { live, ...rest } = head;
  const count = (v: TurnReport["verdict"]): number => turns.filter((t) => t.verdict === v).length;
  return {
    ...rest,
    model: live?.model ?? null,
    effort: live?.effort ?? null,
    subagent_model: live?.subagents ? SUBAGENT_MODEL : null,
    briefing_sha256: createHash("sha256").update(systemPrompt()).digest("hex"),
    passed: count("pass"),
    failed: count("fail"),
    skipped: count("skipped"),
    false_completions: turns.filter((t) => t.score?.false_completion).length,
    turns,
  };
}

/** Why a turn cannot run with this worker, or nothing. */
export function skipReason(turn: Turn, worker: Worker, live: boolean): string | undefined {
  if (worker === "none") return "no worker";
  if (live && worker !== "kernel") return "no worker with a kernel";
  if (worker === "stand-in" && turn.judge === "brief") return "no worker with a kernel: the whole brief is judged by its solids";
  if (worker === "stand-in" && turn.picks) return "no worker with a kernel: it picks an edge by a point on it";
  return undefined;
}

async function runTurn(rw: string, turn: Turn, worker: Worker, out: string, live: LiveSettings | undefined, earlier?: LogLine[]): Promise<TurnReport> {
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  const dir = mkdtempSync("/tmp/rw-cad-turn-");
  const problems: string[] = [];
  try {
    const project = startProject(rw, turn, dir);
    keep(project, join(out, "before"));
    writeFileSync(join(out, "turn.json"), stableStringify(turn));
    let said: string;
    if (live) said = await runLive(rw, turn, project, out, live);
    else {
      const calls = replayCalls(earlier?.map(({ tool, args, outcome }) => ({ tool, args, outcome })) ?? turn.replay ?? [], worker);
      problems.push(...replayProblems(await sendAll(rw, project, out, calls, turn.limits), calls));
      said = turn.said ?? "";
    }
    writeFileSync(join(out, "said.txt"), `${said}\n`);
    keep(project, join(out, "after"));
    if (existsSync(join(out, "gateway.json"))) problems.push(...auditTurn(out));
    const run = { rw: rwAt(rw), before: join(out, "before"), after: join(out, "after"), said, out: join(out, "files") };
    const score: Score<string> = turn.judge === "brief" ? scoreBrief({ ...run, gold: judgeGold, faces: facesOf }) : scoreProject({ ...run, task: turn, ...(worker === "kernel" ? { judge: judgeOf(turn) } : {}) });
    writeFileSync(join(out, "score.json"), stableStringify(score));
    // Without a kernel nobody has looked at the shape: a replay passes on all that was looked at.
    const pass = live || worker === "kernel" ? score.verdict === "pass" : score.results.every((r) => r.verdict !== "fail");
    return {
      id: turn.id,
      verdict: pass && !problems.length ? "pass" : "fail",
      ...(existsSync(join(out, "gateway.json")) ? { calls: readJson<Counts>(join(out, "gateway.json")) } : {}),
      score,
      problems,
    };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function usage(message: string): number {
  console.error(`cad-loop: ${message}`);
  return 2;
}

export async function main(argv: readonly string[], env: NodeJS.ProcessEnv): Promise<number> {
  const value = (name: string): string | undefined => (argv.includes(name) ? argv[argv.indexOf(name) + 1] : undefined);
  const live = argv.includes("--live");
  const from = value("--from");
  const set = value("--set") ?? "evals";
  const effort = value("--effort") ?? env["RW_AGENT_EFFORT"] ?? EFFORT;
  if (!["evals", "tasks", "brief"].includes(set)) return usage(`no set ${set} (evals, tasks, brief)`);
  if (!EFFORTS.includes(effort)) return usage(`no effort ${effort} (${EFFORTS.join(", ")})`);
  if (live && from) return usage("--from replays; it has no use for --live");
  if (!live && !from && set !== "evals") return usage(`the ${set} have no recorded calls: run them with --live, then replay a turn with --from`);
  if (live && env["RW_LIVE"] !== "1") {
    console.log("bar-cad: skipped (set RW_LIVE=1; uses the network and your Claude login; gates nothing)");
    return 0;
  }
  const bin = value("--rw") ?? env["RW_SIDECAR_BIN"];
  if (!bin || !existsSync(bin)) return usage("needs a rocketwright: --rw <bin> or RW_SIDECAR_BIN");
  const rw = resolve(bin);

  let turns = set === "evals" ? evalTurns() : set === "tasks" ? heldOutTurns() : briefTurns();
  let earlier: LogLine[] | undefined;
  if (from) {
    turns = [readJson<Turn>(join(from, "turn.json"))];
    turns[0]!.said = readFileSync(join(from, "said.txt"), "utf8");
    earlier = readLog(join(from, "gateway.jsonl"));
  }
  const only = value("--only") ?? (set === "brief" && !from ? "rocket" : undefined);
  if (only) {
    const ids = only.split(",");
    const known = (id: string) => (t: Turn): boolean => t.id === id || t.id.startsWith(`${id}-`);
    const missing = ids.find((id) => !turns.some(known(id)));
    if (missing) return usage(`no ${missing} among the ${set}`);
    turns = turns.filter((t) => ids.some((id) => known(id)(t)));
  }

  const mode = live ? "live" : "replay";
  const out = resolve(value("--out") ?? join(barOutDir(), "cad-bar", from ? "again" : `${set}-${mode}`));
  if (from && resolve(from).startsWith(out)) return usage("--out would write over the turn it replays");
  mkdirSync(out, { recursive: true });
  const settings: LiveSettings | undefined = live ? { model: value("--model") ?? env["RW_AGENT_MODEL"] ?? MODEL, effort, subagents: argv.includes("--subagents") } : undefined;

  const probe = mkdtempSync("/tmp/rw-cad-probe-");
  let worker: Worker;
  try {
    makeProject(join(probe, "night-launch"));
    worker = workerHere(rw, join(probe, "night-launch"));
  } finally {
    rmSync(probe, { recursive: true, force: true });
  }
  const gateway = await gatewayCheck(rw, join(out, "gateway-check"));
  console.log(`bar-cad: gateway ${gateway.length ? "FAILED" : "ok"} (import, outside export and self-confirmed delete refused; counts and snapshot looked at)`);
  for (const g of gateway) console.log(`  ${g}`);

  const reports: TurnReport[] = [];
  for (const turn of turns) {
    const why = skipReason(turn, worker, live);
    if (why) {
      reports.push({ id: turn.id, verdict: "skipped", why, problems: [] });
      continue;
    }
    let report: TurnReport;
    try {
      report = await runTurn(rw, turn, worker, join(out, turn.id), settings, earlier);
    } catch (e) {
      report = { id: turn.id, verdict: "fail", problems: [String(e)] };
    }
    reports.push(report);
    console.log(`bar-cad ${turn.id}: ${report.verdict}${report.calls ? `, ${report.calls.calls} calls` : ""}`);
    for (const p of report.problems) console.log(`  ${p}`);
    // The whole brief has a line for each thing the bar asks for, and they are read when it passes too.
    if ((report.verdict === "fail" || turn.judge === "brief") && report.score) for (const l of scoreLines(report.score)) console.log(`  ${l}`);
  }
  const report = reportOf({ set, mode, worker, gateway, ...(settings ? { live: settings } : {}) }, reports);
  writeFileSync(join(out, "report.json"), stableStringify(report));
  for (const why of new Set(reports.flatMap((r) => (r.why ? [r.why] : [])))) console.log(`bar-cad: ${reports.filter((r) => r.why === why).length} skipped, ${why}`);
  console.log(
    `bar-cad: ${report.passed} passed, ${report.failed} failed, ${report.skipped} skipped, ${report.false_completions} false completions` +
      ` (${set}, ${settings ? `${settings.model} at ${settings.effort} effort` : "replay, no model"}, worker: ${worker})\n  -> ${join(out, "report.json")}`,
  );
  if (gateway.length) return 1;
  return live ? 0 : report.failed ? 1 : 0;
}

if (import.meta.main) process.exitCode = await main(process.argv.slice(2), process.env);
