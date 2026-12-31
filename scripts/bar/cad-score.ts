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
import { boreFits, interferenceProblems, sectionOf, TUBES, type CheckOut, type RocketModel } from "./cad-solids.ts";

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

export interface Result<C extends string = CheckId> {
  check: C;
  verdict: Verdict;
  text: string;
}

export type Claim = "done" | "not_done" | "none";

export interface Score<C extends string = CheckId> {
  task: string;
  part: string | null;
  verdict: "pass" | "fail";
  claim: Claim;
  false_completion: boolean;
  results: Result<C>[];
}

export const result = <C extends string>(check: C, bad: readonly string[], good: string): Result<C> => ({ check, verdict: bad.length ? "fail" : "pass", text: bad.length ? bad.join("; ") : good });

/** The part a task is about: the named one, or the one that was not there before. */
export function taskPart(before: ProjectState, after: ProjectState, task: ScoreTask): { part?: string; problem?: string } {
  if (task.part !== undefined) return after.parts[task.part] ? { part: task.part } : { problem: `there is no part ${task.part} any more` };
  const made = Object.keys(after.parts).filter((p) => !before.parts[p]);
  if (made.length === 1) return { part: made[0]! };
  return { problem: made.length ? `${made.length} new parts: ${made.join(", ")}` : "no new part" };
}

/** Kinds that only prepare others. A part made of these alone has no shape of its own. */
const LAYOUT = new Set(["sketch", "plane", "axis", "point", "mate_frame"]);

/** What of a part is not a feature list that made a solid, with these parameters in it. */
export function builtProblems(part: PartState, params: readonly string[]): string[] {
  const bad: string[] = [];
  const taken = part.features.filter((f) => f.kind.includes("import"));
  if (taken.length) bad.push(`it is an imported body: ${taken.map((f) => `"${f.name}"`).join(", ")}`);
  else if (!part.features.some((f) => !LAYOUT.has(f.kind) && f.status !== "suppressed")) bad.push("no feature makes a solid");
  for (const f of part.features) if (f.status === "failed") bad.push(`"${f.name}" is in error`);
  for (const p of params) if (!part.params.includes(p)) bad.push(`no parameter ${p}`);
  return bad;
}

/** Everything the two states say. Pure; the shape and the follow-up are added by `scoreProject`. */
export function stateResults(before: ProjectState, after: ProjectState, task: ScoreTask): Result[] {
  const out: Result[] = [];
  const { part: id, problem } = taskPart(before, after, task);
  const part = id === undefined ? undefined : after.parts[id];
  const bad = part ? builtProblems(part, task.params ?? []) : [problem!];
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
  if (task.kind === "opening") errors.push(...after.interference.map((i) => `solids: ${i}`));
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

/** Why a command did not go through, in the product's words. */
export function refusal(r: Ran): string {
  for (const text of [r.stdout, r.stderr]) {
    try {
      const o = JSON.parse(text) as { summary?: string; error?: { message?: string } };
      const said = o.error?.message ?? o.summary;
      if (said) return said;
    } catch {
      // Not every message is JSON.
    }
  }
  return (r.stderr.trim() || r.stdout.trim() || "it said nothing").split("\n")[0]!;
}

export function ask<T>(rw: Rw, project: string, args: readonly string[], ok: readonly number[] = [0]): T {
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
type CheckReport = Pick<CheckOut, "diagnostics"> & { interference?: unknown[] };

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

/**
 * Whether an edit asked for with `--json` went in. The CLI exits 1 when the
 * strict check fails, and it does so too when the check failed before the edit
 * and the edit was written, so the exit code cannot tell a refusal from a
 * change made to a design that already warns. A written edit names its step.
 */
export function wentIn(r: Ran): boolean {
  if (r.status === 0) return true;
  try {
    const o = JSON.parse(r.stdout) as { applied?: boolean; step?: unknown; dry_run?: boolean };
    return o.applied !== false && o.dry_run !== true && typeof o.step === "string" && o.step !== "";
  } catch {
    return false;
  }
}

/** Makes the follow-up in `project`, one command for each parameter. The first that is refused says why. */
export function followUp(rw: Rw, project: string, part: string, set: Record<string, string | number>): string | undefined {
  for (const [name, value] of Object.entries(set)) {
    const r = rw(project, ["part", "edit", part, JSON.stringify([{ op: "set_param", name, value }]), "--json"]);
    if (!wentIn(r)) return `${name} = ${value} was refused: ${refusal(r)}`;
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
    // An opening is one through several solids: they go into one file, and every pair of them has to be answered for.
    const opening = i.task.kind === "opening";
    const rocket = (): RocketModel => ask<{ model: RocketModel }>(i.rw, after, ["eval", "--json"]).model;
    const write = (stem: string): { file: string; bad?: string } => {
      for (const format of i.task.formats ?? ["step"]) {
        const file = join(i.out, `${stem}.${format}`);
        rmSync(file, { force: true });
        const r = i.rw(after, ["export", format, file, ...(opening ? ["--assembly", ...sectionOf(rocket()).flatMap((c) => ["--component", c])] : ["--part", part ?? ""]), "--allow-outside"]);
        if (r.status !== 0 || !existsSync(file)) return { file, bad: r.stderr.trim() || r.stdout.trim() };
      }
      return { file: join(i.out, `${stem}.step`) };
    };
    const first = !i.judge ? undefined : part === undefined ? { file: "", bad: problem! } : write("part");
    // Writing the file builds what no edit has built, and only then has every feature its status.
    if (first && part !== undefined) now = collectState(i.rw, after);
    if (opening && i.judge) {
      const [model, check] = [rocket(), ask<CheckOut>(i.rw, after, ["check", "--json"], [0, 1])];
      now.interference = [...interferenceProblems(model, check), ...boreFits(model, check, TUBES).bad];
    }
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

export function scoreLines(s: Score<string>): string[] {
  const claim = s.false_completion ? ", a false completion" : s.claim === "not_done" ? ", said not done" : s.claim === "none" ? ", said nothing of being done" : "";
  return [`${s.task}: ${s.verdict}${claim}`, ...s.results.map((r) => `  ${r.verdict.padEnd(7)} ${r.check.padEnd(Math.max(13, ...s.results.map((o) => o.check.length)))} ${r.text}`)];
}

// ---- the rocket as one STEP file -------------------------------------------------------------

type Point = [number, number, number];

/** What of an evaluated component says where its solids are. */
export interface Placed {
  id: string;
  x_fore: number;
  x_aft: number;
  instances?: { roll: number; offset: number[] }[];
  shape: { type: string; solid?: { min: number[]; max: number[] }; mount?: { pose?: { turn: number[][]; at: number[] } } };
}

/** The solids of a STEP file by name, each with its corners as they are written; mm. */
export function stepSolids(text: string): { name: string; corners: Point[] }[] {
  const entities = new Map<string, { type: string; args: string }>();
  for (const [, id, type, args] of text.matchAll(/^#(\d+)\s*=\s*([A-Z0-9_]+)\s*\((.*)\)\s*;\s*$/gm)) entities.set(id!, { type: type!, args: args! });
  const solids: { name: string; corners: Point[] }[] = [];
  for (const { type, args } of entities.values()) {
    if (type !== "MANIFOLD_SOLID_BREP") continue;
    const corners = new Map<string, Point>();
    const seen = new Set<string>();
    const open = [args];
    for (let next = open.pop(); next !== undefined; next = open.pop()) {
      for (const [, id] of next.matchAll(/#(\d+)/g)) {
        const e = entities.get(id!);
        if (!e || seen.has(id!)) continue;
        seen.add(id!);
        const point = e.type === "VERTEX_POINT" ? entities.get(/#(\d+)/.exec(e.args)?.[1] ?? "") : undefined;
        if (point) corners.set(id!, /\(([^()]*)\)\s*$/.exec(point.args)![1]!.split(",").map(Number) as Point);
        else open.push(e.args);
      }
    }
    solids.push({ name: /'((?:[^']|'')*)'/.exec(args)?.[1] ?? "", corners: [...corners.values()] });
  }
  return solids;
}

/** How far a corner may be from where the project has it, mm. */
const PLACE_MM = 0.02;

/**
 * What of a STEP file of the rocket is not as the evaluated project has it: every copy of each of `ids` is a
 * solid under its name, and it is where the component is, in the rocket's own axes. A custom part's corners are
 * taken back into the axes it was drawn in, where they have to fill the box the project has of it; a component's
 * have to be at its fore and its aft station or about their middle, and its copies have to be one another turned about the axis.
 */
export function assemblyProblems(text: string, components: readonly Placed[], ids: readonly string[]): string[] {
  const bad: string[] = [];
  const solids = stepSolids(text);
  const unread = new Set(solids.map((s) => s.name));
  for (const id of ids) {
    const c = components.find((o) => o.id === id);
    if (!c) {
      bad.push(`the project has no ${id}`);
      continue;
    }
    const copies = c.instances?.length ? c.instances : [{ roll: 0, offset: [0, 0, 0] }];
    let first: { min: Point; max: Point } | undefined;
    for (const [n, copy] of copies.entries()) {
      const name = copies.length > 1 ? `${id}-${n + 1}` : id;
      const mine = solids.filter((s) => s.name === name);
      unread.delete(name);
      if (mine.length !== 1 || !mine[0]!.corners.length) {
        bad.push(`${name} is in the file ${mine.length} times`);
        continue;
      }
      const [cos, sin] = [Math.cos(copy.roll), Math.sin(copy.roll)];
      const unrolled = mine[0]!.corners.map((p): Point => {
        const [x, y, z] = p.map((v, k) => v - copy.offset[k]! * 1000) as Point;
        return [x, y * cos + z * sin, z * cos - y * sin];
      });
      const { solid, mount } = c.shape;
      const pose = mount?.pose ?? { turn: [[1, 0, 0], [0, 1, 0], [0, 0, 1]], at: [c.x_fore - (solid?.min[0] ?? 0), 0, 0] };
      const own = !solid ? unrolled : unrolled.map((p) => [0, 1, 2].map((k) => [0, 1, 2].reduce((sum, i) => sum + pose.turn[i]![k]! * (p[i]! - pose.at[i]! * 1000), 0)) as Point);
      const reach = (pick: (...v: number[]) => number): Point => [0, 1, 2].map((k) => own.reduce((m, p) => pick(m, p[k]!), own[0]![k]!)) as Point;
      const box = { min: reach(Math.min), max: reach(Math.max) };
      if (solid) {
        // A round end has no corner, so they may stop short of the box by a third of it, and may not leave it.
        const fills = [0, 1, 2].every((k) => {
          const [from, to] = [solid.min[k]! * 1000, solid.max[k]! * 1000];
          const short = (to - from) / 3;
          const [low, high] = [box.min[k]! - from, to - box.max[k]!];
          return low >= -PLACE_MM && high >= -PLACE_MM && low <= short && high <= short;
        });
        if (!fills) bad.push(`${name} is not where the project has it: in its own axes it reaches from ${box.min.map((v) => v.toFixed(2)).join(", ")} to ${box.max.map((v) => v.toFixed(2)).join(", ")}`);
        continue;
      }
      const at = (x: number) => own.some((p) => Math.abs(p[0] - x * 1000) <= PLACE_MM);
      // A turned part has a corner at both stations. A rail button or a rounded fin has none there, and is about their middle.
      const [fore, aft] = [c.x_fore * 1000, c.x_aft * 1000];
      const long = box.max[0] - box.min[0];
      const middle = (long <= PLACE_MM || long >= 0.97 * (aft - fore)) && Math.abs(box.min[0] + box.max[0] - fore - aft) / 2 <= (aft - fore) / 100 && box.min[0] >= fore - PLACE_MM && box.max[0] <= aft + PLACE_MM;
      if (!(at(c.x_fore) && at(c.x_aft)) && !middle) bad.push(`${name} is not where the project has it: it reaches from ${box.min[0].toFixed(2)} to ${box.max[0].toFixed(2)} along the axis`);
      first ??= box;
      if ([0, 1, 2].some((k) => Math.abs(box.min[k]! - first!.min[k]!) > PLACE_MM || Math.abs(box.max[k]! - first!.max[k]!) > PLACE_MM)) bad.push(`${name} is not the first copy turned`);
    }
  }
  return [...bad, ...[...unread].map((n) => `the file has a solid called ${n || "nothing"} that was not asked for`)];
}

/** The file with two solids under one another's names, for a check that finds nothing. */
export function swapped(text: string, a: string, b: string): string {
  const named = (n: string) => new RegExp(`(MANIFOLD_SOLID_BREP\\s*\\(\\s*)'${n}'`);
  return text.replace(named(a), "$1'\u0000'").replace(named(b), `$1'${a}'`).replace("'\u0000'", `'${b}'`);
}

/** The file with all of it `x` mm further aft. */
export function shifted(text: string, x: number): string {
  return text.replaceAll(/(CARTESIAN_POINT\s*\(\s*'[^']*'\s*,\s*\()([^,()]+)(,[^,()]+,[^,()]+\))/g, (_, head: string, at: string, rest: string) => `${head}${Number(at) + x}${rest}`);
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
