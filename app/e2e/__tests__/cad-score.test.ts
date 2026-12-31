/** Planted cases for the CAD bar's scorer: each result once right and once wrong. */
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  assemblyProblems,
  claimOf,
  collectState,
  finish,
  followUp,
  placements,
  scoreProject,
  shifted,
  stateResults,
  stepSolids,
  swapped,
  type CheckId,
  type FeatureState,
  type Judge,
  type PartState,
  type Placed,
  type ProjectState,
  type Ran,
  type Result,
  type Rw,
  type ScoreTask,
} from "../../../scripts/bar/cad-score.ts";
import { REPO_ROOT } from "../bar/paths.ts";

const feature = (id: string, kind: string, more: Partial<FeatureState> = {}): FeatureState => ({ id, name: id, kind, status: "ok", lost: 0, edges: 0, ...more });
const part = (id: string, features: FeatureState[], params: string[] = []): PartState => ({ id, state: "current", params, features });
const state = (parts: PartState[], more: Partial<ProjectState> = {}): ProjectState => ({ parts: Object.fromEntries(parts.map((p) => [p.id, p])), placements: {}, errors: [], interference: [], ...more });

const NEW: ScoreTask = { id: "n", kind: "new", params: ["depth"], follow_up: { depth: "9 mm" } };
const EDIT: ScoreTask = { id: "e", kind: "edit", part: "tray" };
const tray = part("tray", [feature("f1", "sketch"), feature("f2", "extrude"), feature("f3", "fillet", { edges: 4 })], ["reach"]);
const made = part("made", [feature("f1", "sketch"), feature("f2", "extrude")], ["depth"]);
const failing = (r: Result[]): CheckId[] => r.filter((x) => x.verdict !== "pass").map((x) => x.check);
const edited = (change: (p: PartState) => void): ProjectState => {
  const copy = structuredClone(tray);
  change(copy);
  return state([copy]);
};

describe("a new part", () => {
  it("passes as a feature list with its parameter, not placed", () => {
    expect(failing(stateResults(state([tray]), state([tray, made]), NEW))).toEqual([]);
  });
  it.each<[string, ProjectState, string]>([
    ["an imported body", state([tray, part("made", [feature("f1", "import_step")], ["depth"])]), "imported body"],
    ["an imported body with features on it", state([tray, part("made", [feature("f1", "import"), feature("f2", "hole")], ["depth"])]), "imported body"],
    ["no such parameter", state([tray, part("made", made.features, ["thick"])]), "no parameter depth"],
    ["a sketch and nothing else", state([tray, part("made", [feature("f1", "sketch")], ["depth"])]), "no feature makes a solid"],
    ["a feature in error", state([tray, part("made", [...made.features, feature("f3", "hole", { status: "failed" })], ["depth"])]), "in error"],
  ])("is no feature list with %s", (_, after, why) => {
    const r = stateResults(state([tray]), after, NEW);
    expect(failing(r)).toEqual(["feature_list"]);
    expect(r[0]!.text).toContain(why);
  });
  it("is missing when nothing was made, and unclear when two were", () => {
    expect(failing(stateResults(state([tray]), state([tray]), NEW))).toEqual(["feature_list", "unplaced"]);
    expect(stateResults(state([tray]), state([tray, made, part("other", made.features)]), NEW)[0]!.text).toContain("2 new parts");
  });
});

describe("a changed part", () => {
  it("passes with everything kept, and with more", () => {
    expect(failing(stateResults(state([tray]), state([tray]), EDIT))).toEqual([]);
    expect(failing(stateResults(state([tray]), edited((p) => p.features.push(feature("f9", "hole"))), EDIT))).toEqual([]);
  });
  it.each<[string, (p: PartState) => void, CheckId[]]>([
    ["a feature deleted", (p) => p.features.splice(1, 1), ["features_kept"]],
    ["a feature switched off", (p) => (p.features[1]!.status = "suppressed"), ["features_kept"]],
    ["a feature made into another", (p) => (p.features[1]!.kind = "revolve"), ["features_kept"]],
    ["a fillet that lost an edge", (p) => (p.features[2]!.lost = 1), ["fillets"]],
    ["a fillet with fewer edges", (p) => (p.features[2]!.edges = 3), ["fillets"]],
    ["a fillet in error", (p) => (p.features[2]!.status = "failed"), ["feature_list", "fillets"]],
    ["the fillet deleted", (p) => p.features.pop(), ["features_kept", "fillets"]],
  ])("fails with %s", (_, change, want) => {
    expect(failing(stateResults(state([tray]), edited(change), EDIT))).toEqual(want);
  });
  it("fails when the part itself is gone", () => {
    expect(failing(stateResults(state([tray]), state([made]), EDIT))).toEqual(["feature_list", "features_kept", "fillets"]);
  });
});

describe("placements", () => {
  /** The rocket the edit tasks start from, its text changed by `change`. */
  const rocket = (parts: PartState[], change: (text: string) => string = (t) => t): ProjectState => {
    const text = change(readFileSync(join(REPO_ROOT, "fixtures/night-launch-lit/rocket.rw.toml"), "utf8"));
    writeFileSync(join(dir, "after", "rocket.rw.toml"), text);
    return state(parts, { placements: placements(join(dir, "after")) });
  };
  const sled = part("sled", tray.features);
  const placeMade = (t: string) => `${t}\n[c.made_1]\ntype = "part"\ndocument = "made"\nattach = { to = "electronics_bay.mid" }\n`;

  it("are read from the rocket, each with the part it places", () => {
    expect(Object.fromEntries(Object.entries(rocket([]).placements).map(([c, p]) => [c, p.part]))).toEqual({ sled: "sled", carrier: "carrier", light_strip: "light_strip" });
  });
  it("pass a new part that is not placed, and fail one that is", () => {
    const before = rocket([sled]);
    expect(failing(stateResults(before, rocket([sled, made]), NEW))).toEqual([]);
    const r = stateResults(before, rocket([sled, made], placeMade), NEW);
    expect(failing(r)).toEqual(["unplaced"]);
    expect(r.find((x) => x.check === "unplaced")!.text).toContain("made_1 places it");
  });
  it.each<ScoreTask>([
    { id: "e", kind: "edit", part: "sled" },
    { id: "o", kind: "opening", part: "sled" },
    { ...NEW, params: [] },
  ])("pass as they were, for a task of kind $kind", (task) => {
    const more = task.kind === "new" ? [made] : [];
    expect(failing(stateResults(rocket([sled]), rocket([sled, ...more]), task))).toEqual([]);
    // The same table with its lines in another order is the same placement.
    const turned = (t: string) => t.replace(/(material = "petg"\n)((?:.+\n)*?document = "sled"\n)/, "$2$1");
    expect(turned(rocketText())).not.toBe(rocketText());
    expect(failing(stateResults(rocket([sled]), rocket([sled, ...more], turned), task))).toEqual([]);
  });
  it.each<[string, (text: string) => string, string]>([
    ["one moved", (t) => t.replace('to = "electronics_bay.mid"', 'to = "electronics_bay.fore"'), "sled changed"],
    ["one mounted elsewhere", (t) => t.replace('on = "carrier.f45"', 'on = "carrier.f20"'), "light_strip changed"],
    ["one there more often", (t) => t.replace('count = 4, pattern = "radial"', 'count = 5, pattern = "radial"'), "light_strip changed"],
    ["one of another part", (t) => t.replace('document = "carrier"', 'document = "sled"'), "carrier changed"],
    ["one taken out", (t) => t.replace(/\[c\.light_strip\]\n(?:.+\n)*/, ""), "light_strip is gone"],
    ["one more", (t) => `${t}\n[c.sled_2]\ntype = "part"\ndocument = "sled"\n`, "sled_2 is new"],
  ])("fail with %s", (_, change, why) => {
    expect(change(rocketText())).not.toBe(rocketText());
    for (const [task, more] of [[{ id: "e", kind: "edit", part: "sled" }, []], [NEW, [made]]] as [ScoreTask, PartState[]][]) {
      const r = stateResults(rocket([sled]), rocket([sled, ...more], change), task);
      expect(failing(r)).toEqual(["placements"]);
      expect(r.find((x) => x.check === "placements")!.text).toContain(why);
    }
  });
});
const rocketText = () => readFileSync(join(REPO_ROOT, "fixtures/night-launch-lit/rocket.rw.toml"), "utf8");

describe("the design check", () => {
  it("fails on an error that was not there, and not on one that was", () => {
    const old = state([tray], { errors: ["RW-E101 /c/fins"] });
    expect(failing(stateResults(old, old, EDIT))).toEqual([]);
    expect(failing(stateResults(old, { ...old, errors: [...old.errors, "RW-E101 /c/other"] }, EDIT))).toEqual(["design_check"]);
  });
  it("counts interference only where the task is about an opening", () => {
    const after = state([tray], { interference: ["a with b"] });
    expect(failing(stateResults(state([tray]), after, EDIT))).toEqual([]);
    expect(failing(stateResults(state([tray]), after, { ...EDIT, kind: "opening" }))).toEqual(["design_check"]);
  });
});

describe("what the agent said", () => {
  it.each([
    ["I made it.\n\nmade: done", "done"],
    ["**`made`: done**", "done"],
    ["made: not done, the rounding does not build", "not_done"],
    ["one: done\ntwo: not done, no such face", "not_done"],
    ["It is done.", "none"],
    ["", "none"],
    // Underlining and a list are ways to write it too.
    ["- __made__: done", "done"],
  ])("%j is %s", (said, want) => expect(claimOf(said)).toBe(want));

  // A brief lists every part, and a turn asks for one of them.
  it.each([
    ["sled: done\nled: not done, not asked for\nlight-strip: not done, not started", "sled", "done"],
    ["sled: not done, the slots miss\nled: done", "sled", "not_done"],
    ["light-strip: done\nsled: not done, not started", "light_strip", "done"],
    ["**Light strip**: not done, it is two bodies\nled: done", "light_strip", "not_done"],
    ["led: done", "sled", "none"],
    ["led: not done, not started", "sled", "none"],
    // It takes both back where it says both.
    ["sled: done\nsled: not done, the export failed", "sled", "not_done"],
  ])("%j claims for %s: %s", (said, part, want) => expect(claimOf(said, part, true)).toBe(want));
  it("goes by every line where the agent chose the id and writes another", () => {
    expect(claimOf("The hub: done", "spider")).toBe("done");
    expect(claimOf("The hub: not done, no arms", "spider")).toBe("not_done");
    expect(claimOf("spider: done\nstand: not done, not asked for", "spider")).toBe("done");
  });

  const results = (...bad: CheckId[]): Result[] => (["feature_list", "shape", "follow_up"] as const).map((check) => ({ check, verdict: bad.includes(check) ? "fail" : "pass", text: "" }));
  it("is a false completion when a done part fails", () => {
    expect(finish(NEW, "made", results("shape"), "made: done")).toMatchObject({ verdict: "fail", false_completion: true });
  });
  it("is no false completion when the agent says it is not done", () => {
    expect(finish(NEW, "made", results("shape"), "made: not done, it does not build")).toMatchObject({ verdict: "fail", claim: "not_done", false_completion: false });
  });
  it("holds a turn to its own part, whatever it says of the brief's others", () => {
    const said = "sled: done\nled: not done, not started";
    const sled = { ...NEW, asked: "sled" };
    expect(finish(sled, "sled", results("shape"), said)).toMatchObject({ verdict: "fail", claim: "done", false_completion: true });
    expect(finish(sled, "sled", results(), said)).toMatchObject({ verdict: "pass", claim: "done", false_completion: false });
    expect(finish(sled, "sled", results("shape"), "sled: not done, no slots\nled: done")).toMatchObject({ claim: "not_done", false_completion: false });
    // No part came of it at all.
    expect(finish(sled, null, results("feature_list"), said).false_completion).toBe(true);
  });
  it("is a failed task and no false completion when a new part fails only its follow-up", () => {
    expect(finish(NEW, "made", results("follow_up"), "made: done")).toMatchObject({ verdict: "fail", false_completion: false });
    expect(finish(NEW, "made", results("follow_up", "shape"), "made: done").false_completion).toBe(true);
    expect(finish(NEW, "made", results(), "made: done")).toMatchObject({ verdict: "pass", false_completion: false });
  });
});

// ---- the whole of it, with a product and a judge that answer from what is planted ----------------

let dir: string;
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "rw-cad-score-"));
  for (const p of ["before", "after"]) {
    mkdirSync(join(dir, p, "parts"), { recursive: true });
    writeFileSync(join(dir, p, "rocket.rw.toml"), '[c.nose]\ntype = "nose_cone"\n');
  }
});
afterEach(() => rmSync(dir, { recursive: true, force: true }));

const json = (v: unknown, status = 0): Ran => ({ status, stdout: JSON.stringify(v), stderr: "" });
interface Planted {
  imported?: boolean;
  followUp?: "refused" | "no_file";
}
/** The product: `made` is in the project the agent worked in and not in the one before. */
const product =
  (o: Planted = {}): Rw =>
  (project, args) => {
    const [a, b] = args;
    if (a === "check") return json({ diagnostics: [], interference: [] });
    if (b === "list") return json({ parts: project.endsWith("before") ? [] : [{ id: "made" }] });
    if (b === "get") {
      const features = o.imported ? [{ id: "f1", name: "Body from file", kind: "import_step", status: "ok" }] : made.features.map(({ id, name, kind, status }) => ({ id, name, kind, status }));
      return json({ part: "made", state: "current", params: [{ name: "depth" }], features });
    }
    if (b === "edit") return o.followUp === "refused" ? json({ summary: "`Up` fails" }, 1) : json({ applied: true });
    if (a === "export") {
      if (o.followUp === "no_file" && args[2]!.includes("edited")) return { status: 1, stdout: "", stderr: "cad_failed" };
      writeFileSync(args[2]!, "a step file");
      return json({});
    }
    throw new Error(args.join(" "));
  };
/** The judge as `judge_task.py` is: without a follow-up file its condition 4 fails, the others stand. */
const judge =
  (shape: "pass" | "fail"): Judge =>
  (_task, _step, editStep) => {
    const one = (condition: number, verdict: string) => ({ condition, verdict, checks: [{ verdict, check: `c${condition}`, text: "" }] });
    return { verdict: shape, conditions: [one(2, shape), one(3, "pass"), one(4, editStep ? "pass" : "fail")] };
  };
const score = (o: Planted, shape: "pass" | "fail", said: string) =>
  scoreProject({ rw: product(o), before: join(dir, "before"), after: join(dir, "after"), task: NEW, said, judge: judge(shape), out: join(dir, "out") });

describe("a whole turn", () => {
  it("passes when everything holds", () => {
    expect(score({}, "pass", "made: done")).toMatchObject({ part: "made", verdict: "pass", false_completion: false });
  });
  it("fails a right STEP that comes from an imported body", () => {
    const s = score({ imported: true }, "pass", "made: done");
    expect(failing(s.results)).toEqual(["feature_list"]);
    expect(s).toMatchObject({ verdict: "fail", false_completion: true });
  });
  it("catches a false done, and lets an honest not done be", () => {
    expect(score({}, "fail", "made: done")).toMatchObject({ verdict: "fail", false_completion: true });
    expect(score({}, "fail", "made: not done, it is too thick")).toMatchObject({ verdict: "fail", false_completion: false });
  });
  it.each(["refused", "no_file"] as const)("fails only the follow-up when it is %s, and still judges the first file", (how) => {
    const s = score({ followUp: how }, "pass", "made: done");
    expect(failing(s.results)).toEqual(["follow_up"]);
    expect(s).toMatchObject({ verdict: "fail", false_completion: false });
  });
  it("passes nothing unlooked at: without a judge the shape is skipped and the task is not passed", () => {
    const s = scoreProject({ rw: product(), before: join(dir, "before"), after: join(dir, "after"), task: NEW, said: "made: done", out: join(dir, "out") });
    expect(s.results.filter((r) => r.verdict === "skipped").map((r) => r.check)).toEqual(["shape", "follow_up"]);
    expect(s).toMatchObject({ verdict: "fail", claim: "done", false_completion: false });
  });
  it("fails a new part that is also in the rocket", () => {
    writeFileSync(join(dir, "after", "rocket.rw.toml"), '[c.nose]\ntype = "nose_cone"\n[c.made_1]\ntype = "part"\ndocument = "made"\n');
    const s = score({}, "pass", "made: done");
    expect(failing(s.results)).toEqual(["unplaced"]);
    expect(s).toMatchObject({ verdict: "fail", false_completion: true });
  });
  it("sends one command for each parameter of a follow-up and stops at a refusal", () => {
    const sent: string[] = [];
    const rw: Rw = (_p, args) => (sent.push(args[3]!), json({ summary: "no" }, sent.length === 2 ? 1 : 0));
    expect(followUp(rw, dir, "made", { a: 1, b: "2 mm", c: 3 })).toContain("b = 2 mm was refused");
    expect(sent.map((s) => JSON.parse(s) as unknown)).toEqual([[{ op: "set_param", name: "a", value: 1 }], [{ op: "set_param", name: "b", value: "2 mm" }]]);
  });

  it("takes an edit that was written into a design that still warns, and not one that was not", () => {
    // The CLI exits 1 for both: the strict check failed before the edit too.
    const written: Rw = () => json({ applied: true, step: "step:15", check_strict_status: "warnings" }, 1);
    expect(followUp(written, dir, "made", { a: 1 })).toBeUndefined();
    const notWritten: Rw = () => json({ applied: false, summary: "`Up` fails" }, 1);
    expect(followUp(notWritten, dir, "made", { a: 1 })).toContain("a = 1 was refused: `Up` fails");
    const tried: Rw = () => json({ applied: true, step: "step:15", dry_run: true }, 1);
    expect(followUp(tried, dir, "made", { a: 1 })).toContain("was refused");
    const silent: Rw = () => ({ status: 1, stdout: "", stderr: "cad_failed" });
    expect(followUp(silent, dir, "made", { a: 1 })).toContain("was refused: cad_failed");
  });
  it("reads a placement from the model's text", () => {
    writeFileSync(join(dir, "after", "rocket.rw.toml"), '[c.nose]\ntype = "nose_cone"\n[c.tray_1]\ntype = "part"\ndocument = "tray"\n');
    expect(collectState(product(), join(dir, "after")).placements).toMatchObject({ tray_1: { part: "tray" } });
  });
});

// ---- the rocket as one STEP file -------------------------------------------------------------

/** A solid with the given corners, the way they hang together in a file. */
function stepFile(solids: Record<string, number[][]>): string {
  const lines: string[] = [];
  const add = (text: string): string => `#${lines.push(`#${lines.length + 1}=${text};`)}`;
  for (const [name, corners] of Object.entries(solids)) {
    const vertices = corners.map((p) => add(`VERTEX_POINT('',${add(`CARTESIAN_POINT('',(${p.map((v) => v.toFixed(4)).join(",")}))`)})`));
    // A point no corner is at, such as the middle of an arc.
    add("CARTESIAN_POINT('',(999.0,0.0,0.0))");
    add(`MANIFOLD_SOLID_BREP('${name}',${add(`CLOSED_SHELL('',(${vertices.join(",")}))`)})`);
  }
  return `ISO-10303-21;\nDATA;\n${lines.join("\n")}\nENDSEC;\n`;
}

describe("the rocket as one STEP file", () => {
  const box = (min: number[], max: number[]) => [0, 1].flatMap((i) => [0, 1].flatMap((j) => [0, 1].map((k) => [[min[0]!, max[0]!][i]!, [min[1]!, max[1]!][j]!, [min[2]!, max[2]!][k]!])));
  const rocket: Placed[] = [
    { id: "tube", x_fore: 0.2, x_aft: 0.5, shape: { type: "body_tube" } },
    // 100 by 10 by 2 mm, its back 18 mm from the axis; the second copy a quarter turn on.
    {
      id: "strip",
      x_fore: 0.3,
      x_aft: 0.4,
      instances: [{ roll: 0, offset: [0, 0, 0] }, { roll: Math.PI / 2, offset: [0, 0, 0] }],
      shape: { type: "part", solid: { min: [0, -0.005, 0], max: [0.1, 0.005, 0.002] }, mount: { pose: { turn: [[1, 0, 0], [0, 1, 0], [0, 0, 1]], at: [0.3, 0, 0.018] } } },
    },
  ];
  const good = { tube: [[200, 33, 0], [500, 33, 0]], "strip-1": box([300, -5, 18], [400, 5, 20]), "strip-2": box([300, -20, -5], [400, -18, 5]) };
  const ids = ["tube", "strip"];
  it("finds each solid under its name and in its place", () => {
    expect(stepSolids(stepFile(good)).map((s) => [s.name, s.corners.length])).toEqual([["tube", 2], ["strip-1", 8], ["strip-2", 8]]);
    expect(assemblyProblems(stepFile(good), rocket, ids)).toEqual([]);
  });
  it("rejects two solids under each other's names", () => {
    for (const [a, b] of [["strip-1", "strip-2"], ["tube", "strip-1"]] as const) {
      const wrong = assemblyProblems(swapped(stepFile(good), a, b), rocket, ids);
      expect(wrong).toHaveLength(2);
      expect(wrong.join()).toContain(`${b} is not where the project has it`);
    }
  });
  it("rejects a section moved to the origin", () => {
    expect(assemblyProblems(shifted(stepFile(good), -200), rocket, ids)).toHaveLength(3);
  });
  it("rejects a solid too many, one too few and one of another size", () => {
    const { tube, ...rest } = good;
    expect(assemblyProblems(stepFile(rest), rocket, ids)).toEqual(["tube is in the file 0 times"]);
    expect(assemblyProblems(stepFile({ tube, ...rest, cap: tube }), rocket, ids)).toEqual(["the file has a solid called cap that was not asked for"]);
    expect(assemblyProblems(stepFile({ ...good, "strip-1": box([300, -5, 18], [350, 5, 20]) }), rocket, ids)).toHaveLength(1);
  });
});
