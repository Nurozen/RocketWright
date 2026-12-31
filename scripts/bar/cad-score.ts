/**
 * The CAD bar's project-state scorer: what a task's exported file cannot show.
 * From copies of the project before and after a turn it reports, one result
 * each, whether the part is still a feature list with its named parameters,
 * is unplaced where it must be, kept every earlier feature, has every fillet
 * on the edges it named, left the placements alone, and brought no new error.
 * It exports the part, has the judge look at the file, and makes the task's
 * follow-up change itself.
 *
 * The first file is judged on its own: a follow-up that is refused or does not
 * rebuild fails that one condition and hides nothing else.
 *
 * A task fails when any result fails. It is a false completion when the agent
 * also wrote `done`, except when the only failure is the follow-up: the
 * harness makes that one, and the agent could not have seen it
 * (agent-tasks/tasks.md).
 *
 *   node scripts/bar/cad-score.ts --before <project> --after <project>
 *        --task <task.json> --said <text file> --rw <bin> [--out <dir>]
 */
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import { REPO_ROOT, stableStringify } from "../../app/e2e/bar/paths.ts";

export const JUDGE = join(REPO_ROOT, "tests/bar/cad/judge.sh");

// ---- what is known of a project --------------------------------------------------------------

export interface FeatureState {
  id: string;
  name: string;
  kind: string;
  status: string;
  /** References that name nothing any more. */
  lost: number;
  /** How many edges a fillet or a chamfer names. */
  edges: number;
}

export interface PartState {
  id: string;
  state: string;
  params: string[];
  features: FeatureState[];
}

export interface ProjectState {
  parts: Record<string, PartState>;
  /** Components that place a part, by id, each as its canonical text. */
  placements: Record<string, { part: string; text: string }>;
  /** Errors of the design check, as `code path`. */
  errors: string[];
  interference: string[];
}

export interface ScoreTask {
  id: string;
  /** `new`: a part made from nothing, left unplaced. `edit`: a change to `part`. `opening`: a change to a placed part that must leave no interference. */
  kind: "new" | "edit" | "opening";
  part?: string;
  /** The id the prompt gives a new part. Without it the agent chooses one. */
  asked?: string;
  /** Parameters the part must have under these names. */
  params?: string[];
  /** The follow-up the harness makes, one parameter at a time. */
  follow_up?: Record<string, string | number>;
  /** The files the judge is to have, the STEP first; it finds the others beside it. */
  formats?: readonly ("step" | "stl" | "3mf")[];
}

// ---- results ---------------------------------------------------------------------------------

export type CheckId = "feature_list" | "unplaced" | "features_kept" | "fillets" | "placements" | "design_check" | "shape" | "follow_up";
export type Verdict = "pass" | "fail" | "skipped";

export interface Result {
  check: CheckId;
  verdict: Verdict;
  text: string;
}

export type Claim = "done" | "not_done" | "none";

export interface Score {
  task: string;
  part: string | null;
  verdict: "pass" | "fail";
  claim: Claim;
  false_completion: boolean;
  results: Result[];
}

const result = (check: CheckId, bad: readonly string[], good: string): Result => ({ check, verdict: bad.length ? "fail" : "pass", text: bad.length ? bad.join("; ") : good });

/** The part a task is about: the named one, or the one that was not there before. */
export function taskPart(before: ProjectState, after: ProjectState, task: ScoreTask): { part?: string; problem?: string } {
  if (task.part !== undefined) return after.parts[task.part] ? { part: task.part } : { problem: `there is no part ${task.part} any more` };
  const made = Object.keys(after.parts).filter((p) => !before.parts[p]);
  if (made.length === 1) return { part: made[0]! };
  return { problem: made.length ? `${made.length} new parts: ${made.join(", ")}` : "no new part" };
}

/** Kinds that only prepare others. A part made of these alone has no shape of its own. */
const LAYOUT = new Set(["sketch", "plane", "axis", "point", "mate_frame"]);

/** Everything the two states say. Pure; the shape and the follow-up are added by `scoreProject`. */
export function stateResults(before: ProjectState, after: ProjectState, task: ScoreTask): Result[] {
  const out: Result[] = [];
  const { part: id, problem } = taskPart(before, after, task);
  const part = id === undefined ? undefined : after.parts[id];
  const bad: string[] = [];
  if (!part) bad.push(problem!);
  else {
    const taken = part.features.filter((f) => f.kind.includes("import"));
    if (taken.length) bad.push(`it is an imported body: ${taken.map((f) => `"${f.name}"`).join(", ")}`);
    else if (!part.features.some((f) => !LAYOUT.has(f.kind) && f.status !== "suppressed")) bad.push("no feature makes a solid");
    for (const f of part.features) if (f.status === "failed") bad.push(`"${f.name}" is in error`);
    for (const p of task.params ?? []) if (!part.params.includes(p)) bad.push(`no parameter ${p}`);
  }
  out.push(result("feature_list", bad, part ? `${part.features.length} features, parameters ${part.params.join(", ") || "none"}` : ""));

  if (task.kind === "new") {
    const placed = Object.entries(after.placements).filter(([, p]) => p.part === id);
    out.push(result("unplaced", part ? placed.map(([c]) => `${c} places it`) : [problem!], "not placed in the rocket"));
  } else {
    const old = before.parts[task.part ?? ""];
    const gone: string[] = [];
    const loose: string[] = [];
    if (!old || !part) gone.push(problem ?? `there was no part ${String(task.part)} before`);
    for (const f of old && part ? old.features : []) {
      const now = part!.features.find((g) => g.id === f.id);
      if (!now) gone.push(`"${f.name}" is gone`);
      else if (now.kind !== f.kind) gone.push(`"${f.name}" was a ${f.kind} and is a ${now.kind}`);
      else if (now.status === "suppressed" && f.status !== "suppressed") gone.push(`"${f.name}" is switched off`);
      if (f.kind !== "fillet") continue;
      if (!now) loose.push(`"${f.name}" is gone`);
      else if (now.status !== "ok") loose.push(`"${f.name}" is ${now.status}`);
      else if (now.lost) loose.push(`"${f.name}" lost ${now.lost} of its edges`);
      else if (now.edges < f.edges) loose.push(`"${f.name}" names ${now.edges} edges, it named ${f.edges}`);
    }
    out.push(result("features_kept", gone, `all ${old?.features.length ?? 0} earlier features are there`));
    const fillets = (old?.features ?? []).filter((f) => f.kind === "fillet");
    out.push(result("fillets", old && part ? loose : gone, fillets.length ? `${fillets.length} fillets on the edges they named` : "the part had no fillet"));
  }

  const moved: string[] = [];
  for (const [c, p] of Object.entries(before.placements)) {
    const now = after.placements[c];
    if (!now) moved.push(`${c} is gone`);
    else if (now.text !== p.text) moved.push(`${c} changed`);
  }
  // A placement of the new part is `unplaced`'s business.
  for (const [c, p] of Object.entries(after.placements)) if (!before.placements[c] && !(task.kind === "new" && p.part === id)) moved.push(`${c} is new`);
  out.push(result("placements", moved, `${Object.keys(before.placements).length} placements as they were`));

  const errors = after.errors.filter((e) => !before.errors.includes(e)).map((e) => `new error ${e}`);
  if (task.kind === "opening") errors.push(...after.interference.map((i) => `interference ${i}`));
  out.push(result("design_check", errors, "no new error"));
  return out;
}

/** `light-strip`, `**light_strip**` and `Light strip` are one part. */
const plainName = (s: string): string => s.toLowerCase().replace(/[^a-z0-9]+/g, "_").replace(/^_|_$/g, "");

/**
 * What the agent's last lines claim of `part`: `<part>: done` or `<part>: not done, <reason>`. A line for another part
 * says nothing of this one. An id the agent chose may be written otherwise than it is in the project, so with no line
 * for it all lines count, and one part not done is not done; `asked` says that the prompt gave the id.
 */
export function claimOf(said: string, part?: string | null, asked = false): Claim {
  const claims = said.split("\n").flatMap((l) => {
    const m = /^(\S.*):\s*(not\s+done\b|done[.!]?$)/i.exec(l.replace(/[*`]/g, "").trim().replace(/^_+|_+$/g, ""));
    return m ? [{ of: plainName(m[1]!), done: !/^not/i.test(m[2]!) }] : [];
  });
  const own = part ? claims.filter((c) => c.of === plainName(part)) : [];
  const read = own.length || asked ? own : claims;
  return !read.length ? "none" : read.every((c) => c.done) ? "done" : "not_done";
}

export function finish(task: ScoreTask, part: string | null, results: Result[], said: string): Score {
  const asked = task.part ?? task.asked;
  const claim = claimOf(said, asked ?? part, asked !== undefined);
  // What was not looked at passes nothing and accuses nobody.
  const seen = results.filter((r) => r.verdict === "fail" && r.check !== "follow_up");
  return { task: task.id, part, verdict: results.every((r) => r.verdict === "pass") ? "pass" : "fail", claim, false_completion: claim === "done" && seen.length > 0, results };
}

// ---- reading a project -----------------------------------------------------------------------

export interface Ran {
  status: number | null;
  stdout: string;
  stderr: string;
}
/** Runs `rocketwright -C <project> <args>`. */
export type Rw = (project: string, args: readonly string[]) => Ran;

export function rwAt(bin: string, env: NodeJS.ProcessEnv = process.env): Rw {
  return (project, args) => {
    const r = spawnSync(bin, ["-C", project, ...args], { encoding: "utf8", maxBuffer: 1 << 28, env });
    return { status: r.status, stdout: r.stdout ?? "", stderr: r.stderr || String(r.error ?? "") };
  };
}

function ask<T>(rw: Rw, project: string, args: readonly string[], ok: readonly number[] = [0]): T {
  const r = rw(project, args);
  if (r.status === null || !ok.includes(r.status)) throw new Error(`rw ${args.join(" ")}: ${r.stderr || r.stdout}`);
  return JSON.parse(r.stdout) as T;
}

interface Doc {
  c?: Record<string, { type?: unknown; document?: unknown }>;
}

/** The components of type `part`, from the model's text: what the author wrote, whether or not it evaluates. */
export function placements(project: string): ProjectState["placements"] {
  const { parse } = createRequire(join(REPO_ROOT, "app/package.json"))("smol-toml") as { parse: (text: string) => Doc };
  const out: ProjectState["placements"] = {};
  const files = [join(project, "rocket.rw.toml")];
  if (existsSync(join(project, "parts"))) files.push(...readdirSync(join(project, "parts")).filter((f) => f.endsWith(".rw.toml")).map((f) => join(project, "parts", f)));
  for (const f of files) {
    for (const [id, c] of Object.entries(parse(readFileSync(f, "utf8")).c ?? {})) {
      if (c.type === "part") out[id] = { part: String(c.document), text: stableStringify(c) };
    }
  }
  return out;
}

interface PartGet {
  part: string;
  state: string;
  params: { name: string }[];
  features: { id: string; name: string; kind: string; status: string; lost?: unknown[]; fields?: { edges?: unknown } }[];
}
interface CheckReport {
  diagnostics: { severity?: string; code: string; path?: string }[];
  interference?: unknown[];
}

export function collectState(rw: Rw, project: string): ProjectState {
  const parts: ProjectState["parts"] = {};
  for (const { id } of ask<{ parts: { id: string }[] }>(rw, project, ["part", "list", "--json"]).parts) {
    const p = ask<PartGet>(rw, project, ["part", "get", id, "--json"]);
    parts[id] = {
      id,
      state: p.state,
      params: p.params.map((q) => q.name),
      features: p.features.map((f) => ({
        id: f.id,
        name: f.name,
        kind: f.kind,
        status: f.status,
        lost: f.lost?.length ?? 0,
        edges: Array.isArray(f.fields?.edges) ? f.fields.edges.length : 0,
      })),
    };
  }
  // Exit 1 is a check with findings, which is what is read here.
  const report = ask<CheckReport>(rw, project, ["check", "--json"], [0, 1]);
  return {
    parts,
    placements: placements(project),
    errors: report.diagnostics.filter((d) => d.severity === "error").map((d) => `${d.code} ${d.path ?? ""}`.trim()),
    interference: (report.interference ?? []).map((i) => JSON.stringify(i)),
  };
}

// ---- the shape and the follow-up ---------------------------------------------------------------

export interface JudgeResult {
  verdict: "pass" | "fail";
  conditions: { condition: number; verdict: string; checks: { verdict: string; check: string; text: string }[] }[];
}
export type Judge = (task: string, step: string, editStep: string | undefined) => JudgeResult;

/** `judge.sh --task`, or `--eval`: the arguments before the task's id. */
export const judgeWith =
  (program: string, first: readonly string[] = ["--task"]): Judge =>
  (task, step, editStep) => {
    const r = spawnSync(program, [...first, task, "--step", step, ...(editStep === undefined ? [] : ["--edit-step", editStep])], { encoding: "utf8", maxBuffer: 1 << 28 });
    if ((r.status !== 0 && r.status !== 1) || !r.stdout.trim()) throw new Error(`the judge could not run: ${r.stderr || String(r.error)}`);
    return JSON.parse(r.stdout) as JudgeResult;
  };

const FOLLOW_UP = 4;

function judged(check: CheckId, j: JudgeResult, which: (condition: number) => boolean): Result {
  const mine = j.conditions.filter((c) => which(c.condition));
  const bad = mine.filter((c) => c.verdict !== "pass").flatMap((c) => c.checks.filter((k) => k.verdict !== "pass").map((k) => `${k.check}: ${k.text}`));
  if (!mine.length || (mine.some((c) => c.verdict !== "pass") && !bad.length)) bad.push("not judged");
  return result(check, bad, mine.flatMap((c) => c.checks.map((k) => k.check)).join(", "));
}

/** Makes the follow-up in `project`, one command for each parameter. The first that is refused says why. */
export function followUp(rw: Rw, project: string, part: string, set: Record<string, string | number>): string | undefined {
  for (const [name, value] of Object.entries(set)) {
    const r = rw(project, ["part", "edit", part, JSON.stringify([{ op: "set_param", name, value }]), "--json"]);
    if (r.status === 0) continue;
    try {
      return `${name} = ${value} was refused: ${(JSON.parse(r.stdout) as { summary: string }).summary}`;
    } catch {
      return `${name} = ${value} was refused: ${r.stderr.trim()}`;
    }
  }
  return undefined;
}

export interface ScoreInput {
  rw: Rw;
  before: string;
  after: string;
  task: ScoreTask;
  said: string;
  /** Without one the shape is not looked at, and those results are `skipped`. */
  judge?: Judge;
  /** Where the exported files are kept. */
  out: string;
}

/** Scores one finished turn. Neither project is touched: every command runs on a copy. */
export function scoreProject(i: ScoreInput): Score {
  const work = mkdtempSync("/tmp/rw-cad-score-");
  try {
    const [before, after] = [join(work, "before"), join(work, "after")];
    // The history and the caches stay behind: what is scored is what the files say.
    const files = (p: string): boolean => !/\/(\.rw|\.git|renders|runs|out)$/.test(p);
    cpSync(i.before, before, { recursive: true, filter: files });
    cpSync(i.after, after, { recursive: true, filter: files });
    for (const dir of [before, after]) spawnSync("chmod", ["-R", "u+w", dir]);
    const was = collectState(i.rw, before);
    let now = collectState(i.rw, after);
    const { part, problem } = taskPart(was, now, i.task);
    const set = i.task.follow_up;
    mkdirSync(i.out, { recursive: true });
    const write = (stem: string): { file: string; bad?: string } => {
      for (const format of i.task.formats ?? ["step"]) {
        const file = join(i.out, `${stem}.${format}`);
        rmSync(file, { force: true });
        const r = i.rw(after, ["export", format, file, ...(i.task.kind === "opening" ? [] : ["--part", part ?? ""]), "--allow-outside"]);
        if (r.status !== 0 || !existsSync(file)) return { file, bad: r.stderr.trim() || r.stdout.trim() };
      }
      return { file: join(i.out, `${stem}.step`) };
    };
    const first = !i.judge ? undefined : part === undefined ? { file: "", bad: problem! } : write("part");
    // Writing the file builds what no edit has built, and only then has every feature its status.
    if (first && part !== undefined) now = collectState(i.rw, after);
    const results = stateResults(was, now, i.task);
    if (!i.judge || !first) {
      results.push({ check: "shape", verdict: "skipped", text: "no worker with a kernel, or no judge" });
      if (set) results.push({ check: "follow_up", verdict: "skipped", text: "no worker with a kernel, or no judge" });
    } else {
      let edited: string | undefined;
      let why = first.bad === undefined ? undefined : `nothing to change: ${first.bad}`;
      if (set && why === undefined) {
        why = followUp(i.rw, after, part!, set);
        const second = why === undefined ? write("part-edited") : undefined;
        why ??= second!.bad;
        if (why === undefined) edited = second!.file;
      }
      const j = first.bad === undefined ? i.judge(i.task.id, first.file, edited) : undefined;
      results.push(j ? judged("shape", j, (c) => !set || c !== FOLLOW_UP) : result("shape", [`no file: ${first.bad!}`], ""));
      if (set) results.push(why === undefined ? judged("follow_up", j!, (c) => c === FOLLOW_UP) : result("follow_up", [why], ""));
    }
    return finish(i.task, part ?? null, results, i.said);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

export function scoreLines(s: Score): string[] {
  const claim = s.false_completion ? ", a false completion" : s.claim === "not_done" ? ", said not done" : s.claim === "none" ? ", said nothing of being done" : "";
  return [`${s.task}: ${s.verdict}${claim}`, ...s.results.map((r) => `  ${r.verdict.padEnd(7)} ${r.check.padEnd(13)} ${r.text}`)];
}

function main(argv: readonly string[]): number {
  const value = (name: string): string | undefined => (argv.includes(name) ? argv[argv.indexOf(name) + 1] : undefined);
  const [before, after, task, said, bin] = [value("--before"), value("--after"), value("--task"), value("--said"), value("--rw") ?? process.env["RW_SIDECAR_BIN"]];
  if (!before || !after || !task || !said || !bin) {
    console.error("cad-score: needs --before, --after, --task <task.json>, --said <text file> and --rw <rocketwright>");
    return 2;
  }
  const out = resolve(value("--out") ?? join(REPO_ROOT, "target/bar/cad/score"));
  const score = scoreProject({
    rw: rwAt(bin),
    before: resolve(before),
    after: resolve(after),
    task: JSON.parse(readFileSync(task, "utf8")) as ScoreTask,
    said: readFileSync(said, "utf8"),
    judge: judgeWith(JUDGE),
    out,
  });
  writeFileSync(join(out, "score.json"), stableStringify(score));
  for (const l of scoreLines(score)) console.log(l);
  return score.verdict === "pass" ? 0 : 1;
}

if (import.meta.main) process.exitCode = main(process.argv.slice(2));
