import { spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { REPO_ROOT } from "../bar/paths.ts";
import { TOOLS, type LogLine } from "../../../scripts/bar/cad-gateway.ts";
import { briefTurns, evalTurns, heldOutTurns, liveOptions, main, replayCalls, replayProblems, reportOf, skipReason, SUBAGENT_MODEL, systemPrompt, type Turn } from "../../../scripts/bar/cad-loop.ts";
import { goldCondition } from "../../../scripts/bar/cad-brief.ts";
import { claimOf } from "../../../scripts/bar/cad-score.ts";
import { examples, verdict } from "../../../scripts/bar/cad-docs.ts";

const EVALS = join(REPO_ROOT, "tests/bar/cad/evals");
const line = (tool: string, outcome: string): LogLine => ({ n: 1, tool, args: {}, stripped: [], decision: "passed", outcome, ms: 0 });

describe("the eval suite", () => {
  const turns = evalTurns();
  it("has at least twelve cases, as its generator writes them", () => {
    expect(turns.length).toBeGreaterThanOrEqual(12);
    const r = spawnSync("python3", [join(EVALS, "make_evals.py"), "--check"], { encoding: "utf8" });
    expect(r.stdout + r.stderr).toContain("as written");
  });
  it("can be replayed through the gateway, scored and changed afterward", () => {
    const expected = (JSON.parse(readFileSync(join(EVALS, "expected.json"), "utf8")) as { tasks: Record<string, unknown> }).tasks;
    expect(Object.keys(expected).sort()).toEqual(turns.map((t) => t.id).sort());
    for (const t of turns) {
      expect(t.replay!.filter((c) => !TOOLS.has(c.tool)), t.id).toEqual([]);
      expect(claimOf(t.said!), t.id).toBe("done");
      expect(Object.keys(t.follow_up!), t.id).toEqual(t.params);
      for (const p of t.params!) expect(t.kind === "edit" || t.prompt.includes(p), `${t.id} does not name ${p}`).toBe(true);
      expect(t.part === undefined, t.id).toBe(t.kind === "new");
    }
  });
});

describe("the other sets", () => {
  it("reads the sixteen held-out tasks from their own files", () => {
    const tasks = heldOutTurns();
    expect(tasks).toHaveLength(16);
    expect(tasks.filter((t) => t.kind === "new" && t.follow_up && !t.part)).toHaveLength(12);
    expect(tasks.filter((t) => t.kind === "edit").map((t) => t.part)).toEqual(["sled", "sled", "sled"]);
    // The one about an opening starts in the lit rocket, where the parts are placed.
    expect(tasks.filter((t) => t.rocket).map((t) => [t.kind, t.rocket, t.parts])).toEqual([["opening", "night-launch-lit", []]]);
    for (const t of tasks) expect(t.limits).toEqual({ calls: 80, minutes: 15 });
  });
  it("gives the brief whole, and judges each part as files a person would send", () => {
    const sled = briefTurns().find((t) => t.id === "sled")!;
    expect(sled.prompt).toContain("### 4. Electronics sled");
    expect(sled).toMatchObject({ follow_up: { sled_length: "170 mm" }, formats: ["step", "stl", "3mf"], limits: { calls: 300, minutes: 45 } });
  });
  it("asks for the whole rocket first, in the brief's own words and with no part named to make alone", () => {
    const [whole, ...alone] = briefTurns();
    expect(whole).toMatchObject({ id: "rocket", judge: "brief", parts: [], limits: { calls: 300, minutes: 45 } });
    expect(whole!.prompt).toContain("place them, check your work, and export every part");
    expect(whole!.part ?? whole!.asked).toBeUndefined();
    expect(alone.map((t) => [t.id, t.judge])).toEqual([["sled", "gold"], ["led", "gold"], ["light_strip", "gold"], ["carrier", "gold"]]);
  });
  it("takes a judge's skipped check for a failed one", () => {
    expect(goldCondition(2, 0, "PASS    step volume  1\nPASS    stl  size  2\nINFO    step x  y\n")).toMatchObject({ verdict: "pass", checks: [{}, {}] });
    expect(goldCondition(2, 0, "PASS    step volume  1\nSKIPPED stl  slicer  none\n").verdict).toBe("fail");
    expect(goldCondition(2, 1, "FAIL    step volume  1\n").verdict).toBe("fail");
    expect(goldCondition(2, 0, "").verdict).toBe("fail");
  });
});

describe("a replay", () => {
  const calls = [
    { tool: "part_edit", args: { part: "a", ops: [], expect: { bodies: 1 } }, outcome: "not_applied" },
    { tool: "part_edit", args: { part: "a", ops: [], expect: { bodies: 1 } } },
  ];
  it("sends the calls as they are to a kernel, and without numbers to a stand-in", () => {
    expect(replayCalls(calls, "kernel")).toEqual(calls);
    expect(replayCalls(calls, "stand-in")).toEqual([{ tool: "part_edit", args: { part: "a", ops: [] } }]);
  });
  it("goes wrong when a call fails, and when one that has to be turned down is not", () => {
    expect(replayProblems([line("part_edit", "not_applied"), line("part_edit", "ok")], calls)).toEqual([]);
    expect(replayProblems([line("part_edit", "ok"), line("part_edit", "cad_failed")], calls)).toHaveLength(2);
  });
  it("skips what the worker cannot do, and says so", () => {
    const turn = evalTurns()[0]!;
    expect(skipReason(turn, "none", false)).toBe("no worker");
    expect(skipReason({ ...turn, picks: true }, "stand-in", false)).toContain("no worker with a kernel");
    expect(skipReason({ ...turn, picks: false }, "stand-in", false)).toBeUndefined();
    expect(skipReason({ ...turn, picks: false }, "stand-in", true)).toContain("no worker with a kernel");
    expect(skipReason(turn, "kernel", true)).toBeUndefined();
    expect(skipReason(briefTurns()[0]!, "stand-in", false)).toContain("no worker with a kernel");
  });
});

describe("a live session", () => {
  const limits: Turn["limits"] = { calls: 80, minutes: 15 };
  const options = (subagents = false) => liveOptions({ model: "m", effort: "high", subagents }, ["gateway.ts"], "/tmp/x", limits, { HOME: "/h", PATH: "/p", RW_CAD_WORKER: "/w", RW_SIDECAR_BIN: "/s", CLAUDECODE: "1" });
  const may = async (o: ReturnType<typeof options>, tool: string) => (await (o["canUseTool"] as (t: string, i: object) => Promise<{ behavior: string }>)(tool, {})).behavior;
  it("has the gateway for its only server, no built-in tool and no settings", async () => {
    const o = options();
    expect(o).toMatchObject({ model: "m", effort: "high", tools: [], settingSources: [], strictMcpConfig: true });
    expect(Object.keys(o["mcpServers"] as object)).toEqual(["lecturn"]);
    expect(await may(o, "mcp__lecturn__rw_part_edit")).toBe("allow");
    for (const t of ["Bash", "Read", "Agent", "mcp__other__x"]) expect(await may(o, t), t).toBe("deny");
  });
  it("does not see where the harness keeps things, and starts subagents on their own model", async () => {
    const env = options()["env"] as Record<string, string>;
    expect(env).toEqual({ HOME: "/h", PATH: "/p", CLAUDE_CODE_SUBAGENT_MODEL: SUBAGENT_MODEL });
    expect(await may(options(true), "Agent")).toBe("allow");
  });
  it("is told what the app tells its agent, and the briefing", () => {
    expect(systemPrompt()).toContain("rw_design_check");
    expect(systemPrompt()).toContain("# Making a custom part");
  });
  it("does not start without RW_LIVE=1", async () => {
    expect(await main(["--set", "tasks", "--live"], {})).toBe(0);
    expect(await main(["--set", "tasks"], {})).toBe(2);
    expect(await main(["--set", "other"], {})).toBe(2);
    expect(existsSync(join(REPO_ROOT, "target/bar/cad-bar/tasks-live"))).toBe(false);
  });
});

it("reports the model and the briefing a result holds for", () => {
  const live = { model: "m", effort: "high", subagents: false };
  const score = { task: "a", part: "a", verdict: "fail" as const, claim: "done" as const, false_completion: true, results: [] };
  const r = reportOf({ set: "evals", mode: "live", worker: "kernel", gateway: [], live }, [
    { id: "a", verdict: "fail", problems: [], score },
    { id: "b", verdict: "skipped", why: "x", problems: [] },
  ]);
  expect(r).toMatchObject({ model: "m", effort: "high", passed: 0, failed: 1, skipped: 1, false_completions: 1 });
  expect(r.briefing_sha256).toMatch(/^[0-9a-f]{64}$/);
});

describe("the briefing's examples", () => {
  const found = examples("custom-parts.md", readFileSync(join(REPO_ROOT, "docs/agents/custom-parts.md"), "utf8"));
  it("are found, each a call with its numbers", () => {
    expect(found.length).toBeGreaterThanOrEqual(6);
    expect(new Set(found.map((e) => e.tool))).toEqual(new Set(["part_edit", "part_place"]));
    for (const e of found.filter((e) => e.tool === "part_edit")) expect((JSON.parse(e.text) as { expect?: object }).expect, `line ${e.line}`).toBeDefined();
    expect(found.some((e) => e.refused)).toBe(true);
  });
  it("are wrong when the product says so, and skipped when nothing could be built", () => {
    const refused = (reason: string) => ({ structuredContent: { applied: false, refused: { reason }, summary: "no" } });
    const unavailable = { isError: true, _meta: { "rw/error": { code: "cad_unavailable" } } };
    expect(verdict({ refused: false }, "kernel", { structuredContent: { applied: false, dry_run: true } })).toEqual({});
    expect(verdict({ refused: false }, "kernel", refused("expect")).problem).toBe("no");
    expect(verdict({ refused: true }, "kernel", refused("expect"))).toEqual({});
    expect(verdict({ refused: true }, "kernel", { structuredContent: { applied: true } }).problem).toContain("was not");
    expect(verdict({ refused: false }, "none", unavailable)).toEqual({ skipped: true });
    expect(verdict({ refused: false }, "none", refused("op")).problem).toBe("no");
  });
});
