/**
 * The CAD bar's scorer for the whole brief (B1): the lit rocket an agent leaves
 * behind, against the gold parts and the brief's own numbers. One result for
 * each thing that has to hold, so a run that fails says where:
 *
 * - what the agent said, and which parts are in the rocket and how often;
 * - the agent's own files of the four parts, and the payload section as one
 *   STEP file, each looked at by the judge;
 * - the design check: no new error, an answer for every two solids that can
 *   touch, and a fit in its tube for every copy of a part. What can touch is
 *   worked out here from the boxes, so an answer that is missing is missed;
 * - mass and centre of each part, from the gold volumes and the brief's
 *   densities and not from anything the product says;
 * - which faces give off light: by where they are in the exported solid and
 *   which way they face in the rocket, since the gold parts give off none and a
 *   count would pass any sixteen faces;
 * - the brief's three changes, each on its own copy of the finished state. That
 *   it is one change and not two is looked at as well;
 * - the pictures for the critics, drawn by the CLI, which opens no window.
 *
 * It needs a CAD worker with a kernel and the judge's Python. The project is
 * not touched: everything runs on copies.
 *
 *   node scripts/bar/cad-brief.ts --after <project> [--before <project>]
 *        --said <text file> --rw <bin> [--out <dir>]
 *   ... --after fixtures/night-launch-lit --made
 *        a project nobody exported from and nobody spoke for: its files are
 *        made first, and each part counts as said to be done
 *   ... --selftest   the lit fixture, then the same with one thing wrong at a
 *        time; each has to fail on the right line and on no other
 */
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { basename, join, relative, resolve } from "node:path";
import { inflateSync } from "node:zlib";
import { readJson, REPO_ROOT, stableStringify } from "../../app/e2e/bar/paths.ts";
import { ask, assemblyProblems, builtProblems, claimOf, collectState, followUp, JUDGE, refusal, result, rwAt, scoreLines, wentIn, type JudgeResult, type ProjectState, type Result, type Rw, type Score } from "./cad-score.ts";
import { boreFits, copiesOf, interferenceProblems, moved, nameOf, pairName, pairsThatCanTouch, sectionOf, TUBES, turned, type CheckOut, type Copy, type Look, type Ref, type RocketModel } from "./cad-solids.ts";

// ---- the brief's numbers -----------------------------------------------------------------------

const GOLD = join(REPO_ROOT, "tests/bar/cad/gold/lit-rocket");

/** The parts by the ids the brief gives them, with the gold part and the parameters each must have. */
export const BRIEF_PARTS = {
  sled: { gold: "sled", params: ["sled_length"] },
  led: { gold: "led", params: [] },
  light_strip: { gold: "light-strip", params: ["led_count"] },
  carrier: { gold: "carrier", params: [] },
} as const satisfies Record<string, { gold: string; params: readonly string[] }>;
export type BriefPart = keyof typeof BRIEF_PARTS;
const IDS = Object.keys(BRIEF_PARTS) as BriefPart[];

const TUBE = "payload_tube";
/** How often each part is in the rocket. The bare LED is a part and is not in it. */
const PLACED: Record<string, number> = { sled: 1, carrier: 1, light_strip: 4 };
/** kg/m^3 of a printed part and of the clear tube, and kg for each metre of strip with its LEDs. */
const [PRINTED, CLEAR, PER_METRE] = [1270, 1200, 0.03];
/** mm: the clear tube, how far in from its fore end the carrier and the strips begin, and the length of a strip. */
const [TUBE_LENGTH, CARRIER_IN, STRIP_IN, STRIP_LENGTH] = [300, 10, 17.2, 265.6];
/** The middle of the first LED from the end of the strip, the pitch, and the floor of a window from the axis of the rocket, mm. */
const LIGHT = { first: 8.3, pitch: 16.6, count: 16, fewer: 12, disc: 4, out: Math.sqrt(19 ** 2 - 5.2 ** 2) + 1.3 };

const MASS_WITHIN = 0.01;
const CENTRE_MM = 0.5;
/** As the judge holds the place of a round face. */
const FACE_MM = 0.02;

interface GoldNumbers {
  volume_mm3: number;
  centre_of_mass_mm: number[];
}
const goldStep = (name: string): GoldNumbers => readJson<{ parts: Record<string, { step: GoldNumbers }> }>(join(GOLD, "metrics.json")).parts[name]!.step;

// ---- the design check ------------------------------------------------------------------------------

/** Nothing shares space, and there is an answer for every pair that can. */
export const interferenceResult = (model: RocketModel, check: CheckOut): Result<"interference"> =>
  result("interference", interferenceProblems(model, check), `${pairsThatCanTouch(model).length} pairs that can touch, every one apart or in contact`);

/** Every copy of a part is inside the bore of the tube the brief has it in. */
export function boreFitResult(model: RocketModel, check: CheckOut): Result<"bore_fit"> {
  const { bad, room } = boreFits(model, check, TUBES);
  return result("bore_fit", bad, `to the wall: ${room.join(", ")}`);
}

// ---- mass and centre ---------------------------------------------------------------------------------

/** What the brief makes of one component: kg, and where its centre is along the rocket, mm. */
interface Expected {
  component: string;
  mass: number;
  x: number;
}

/** Worked out from the gold volumes and the brief alone. Only the sled's station is the project's, for the brief leaves it open. */
export function expectedMasses(model: RocketModel): Expected[] {
  const tube = model.components.find((c) => c.id === TUBE);
  const fore = (tube?.x_fore ?? NaN) * 1000;
  const assembly = goldStep("light-assembly").volume_mm3 - goldStep("carrier").volume_mm3 - 4 * goldStep("light-strip").volume_mm3;
  const out: Expected[] = [{ component: TUBE, mass: assembly * 1e-9 * CLEAR, x: fore + TUBE_LENGTH / 2 }];
  const of = new Map<string, Copy[]>();
  for (const c of copiesOf(model)) of.set(c.ref.component, [...(of.get(c.ref.component) ?? []), c]);
  for (const [component, copies] of of) {
    const { document, turn, min } = copies[0]!;
    if (!PLACED[document]) continue;
    if (document === "light_strip") {
      out.push({ component, mass: (copies.length * STRIP_LENGTH * PER_METRE) / 1000, x: fore + STRIP_IN + STRIP_LENGTH / 2 });
      continue;
    }
    const gold = goldStep(BRIEF_PARTS[document as BriefPart].gold);
    // Either end may be the front one.
    const along = turn[0]![0]! < 0 ? (document === "sled" ? 150 : 280) - gold.centre_of_mass_mm[0]! : gold.centre_of_mass_mm[0]!;
    out.push({ component, mass: gold.volume_mm3 * 1e-9 * PRINTED, x: along + (document === "carrier" ? fore + CARRIER_IN : min[0]) });
  }
  return out;
}

const grams = (kg: number): string => `${(kg * 1000).toFixed(2)} g`;

/** Each part's mass and centre, and what they do to the rocket's. */
export function massResults(model: RocketModel, before: CheckOut["mass"], after: CheckOut["mass"]): Result<"mass" | "centre">[] {
  const want = expectedMasses(model);
  const [mass, centre]: [string[], string[]] = [[], []];
  const good: string[] = [];
  const off = (got: number, of: number): string => `${grams(got)}, not ${grams(of)} (${(100 * (got / of - 1)).toFixed(2)} %)`;
  for (const w of want) {
    const got = after.components.find((c) => c.component === w.component);
    if (!got) {
      mass.push(`no mass of ${w.component}`);
      continue;
    }
    good.push(`${w.component} ${grams(got.mass)}`);
    if (!(Math.abs(got.mass / w.mass - 1) <= MASS_WITHIN)) mass.push(`${w.component} is ${off(got.mass, w.mass)}`);
    if (!(Math.abs(got.cg * 1000 - w.x) <= CENTRE_MM)) centre.push(`the centre of ${w.component} is ${(got.cg * 1000).toFixed(2)} mm from the nose tip, not ${w.x.toFixed(2)}`);
  }
  for (const document of Object.keys(PLACED)) {
    if (copiesOf(model).some((c) => c.document === document)) continue;
    mass.push(`${document} is not in the rocket`);
    centre.push(`${document} is not in the rocket`);
  }
  const added = want.filter((w) => w.component !== TUBE);
  const sum = added.reduce((s, w) => s + w.mass, 0);
  const rise = after.liftoff - before.liftoff;
  if (sum > 0 && !(Math.abs(rise / sum - 1) <= MASS_WITHIN)) mass.push(`the rocket gained ${off(rise, sum)}`);
  const cg = (before.liftoff * before.cg * 1000 + added.reduce((s, w) => s + w.mass * w.x, 0)) / (before.liftoff + sum);
  if (!(Math.abs(after.cg * 1000 - cg) <= CENTRE_MM)) centre.push(`the rocket's centre is ${(after.cg * 1000).toFixed(2)} mm from the nose tip, not ${cg.toFixed(2)}`);
  return [
    result("mass", mass, `${good.join(", ")}; the rocket gained ${grams(rise)}, ${grams(sum)} by the brief`),
    result("centre", centre, `each within ${CENTRE_MM} mm; the rocket's is ${(after.cg * 1000).toFixed(2)} mm from the nose tip, ${cg.toFixed(2)} by the brief`),
  ];
}

// ---- the faces that give off light ---------------------------------------------------------------------

/** A flat face of an exported solid, in the axes of the file (tests/bar/cad/step_faces.py). */
export interface FlatFace {
  middle_mm: number[];
  /** Out of the solid. */
  out: number[];
  /** The diameter, when it is a whole disc. */
  disc_mm: number | null;
  /** Which of the points asked about are on it. */
  holds: number[];
}

const shines = (l: Look["look"] | null | undefined): boolean => l?.emission !== undefined && !/^#0{6}$/.test(l.emission) && (l.emission_strength ?? 1) > 0;

/** The faces of the strip that give off light, by name, as the product draws them. A body or a component that does is named in `whole`. */
export function litFaces(model: RocketModel): { faces: string[]; whole: string[] } {
  const row = model.parts?.["light_strip"]?.row;
  const strips = model.components.filter((c) => c.shape.document === "light_strip");
  const looks = (row?.looks ?? []).filter((l) => shines(l.look));
  return {
    faces: looks.flatMap((l) => l.faces ?? []),
    whole: [
      ...looks.flatMap((l) => l.bodies ?? []).map((b) => `the whole body ${b} gives off light`),
      ...strips.filter((c) => shines(c.appearance)).map((c) => `all of ${c.id} gives off light`),
      ...(row ? [] : ["light_strip is not built"]),
      ...strips.filter((c) => row && c.shape.key !== row.key).map((c) => `${c.id} is placed at other sizes than the part has`),
    ],
  };
}

/**
 * The faces that give off light are the floors of the windows, all of them and no other. `faces` are the flat faces of
 * the strip's STEP file, and `holds` counts through `lit`. Where a floor has to be is worked out in the rocket: over
 * the middle of an LED, as far from the axis as the flats, the strip and the depth of a window put it, facing away from it.
 */
export function emissionResult<C extends string>(check: C, model: RocketModel, lit: readonly string[], faces: readonly FlatFace[], count: number): Result<C> {
  const bad: string[] = [...litFaces(model).whole];
  if (lit.length !== count) bad.push(`${lit.length} faces give off light, not ${count}`);
  const of = lit.map((_, i) => faces.find((f) => f.holds.includes(i)));
  const lost = lit.filter((_, i) => !of[i]);
  if (lost.length) bad.push(`${lost.length} are no flat faces: ${lost.slice(0, 2).join(", ")}`);
  const flat = of.filter((f) => f !== undefined);
  const discs = flat.filter((f) => f.disc_mm !== null && Math.abs(f.disc_mm - LIGHT.disc) <= FACE_MM);
  if (discs.length !== flat.length) bad.push(`${flat.length - discs.length} are no discs of ${LIGHT.disc} mm, the first about ${flat.find((f) => !discs.includes(f))!.middle_mm.map((v) => v.toFixed(2)).join(", ")}`);
  const strips = copiesOf(model).filter((c) => c.document === "light_strip");
  if (!strips.length) bad.push("no strip is in the rocket");
  for (const c of strips) {
    const places = Array.from({ length: count }, (_, k) => c.min[0] + LIGHT.first + LIGHT.pitch * k);
    const taken = new Set<number>();
    let [wrongWay, elsewhere] = [0, 0];
    for (const f of discs) {
      const [m, out] = [moved(c, f.middle_mm), turned(c.turn, f.out)];
      const from = Math.hypot(m[1], m[2]);
      if ((out[1] * m[1] + out[2] * m[2]) / from < 1 - 1e-6) wrongWay++;
      const at = places.findIndex((x, k) => !taken.has(k) && Math.abs(x - m[0]) <= FACE_MM);
      if (at < 0 || Math.abs(from - LIGHT.out) > FACE_MM) elsewhere++;
      else taken.add(at);
    }
    if (wrongWay) bad.push(`${wrongWay} of ${nameOf(c.ref)} do not face away from the axis`);
    if (elsewhere) bad.push(`${elsewhere} of ${nameOf(c.ref)} are not where a window has its floor`);
  }
  return result(check, bad, `the ${count} window floors of each strip, facing out, and no other face`);
}

// ---- the changes ------------------------------------------------------------------------------------------

interface Change {
  id: "change_sled_length" | "change_led_count" | "change_tube_length";
  /** The one value in the project's files that is another afterward, and what it is then. */
  at: string;
  to: string | number;
  gold: string;
  part?: BriefPart;
}

export const CHANGES: readonly Change[] = [
  { id: "change_sled_length", at: "sled.params.sled_length", to: "170 mm", gold: "sled-L170", part: "sled" },
  { id: "change_led_count", at: "light_strip.params.led_count", to: LIGHT.fewer, gold: "light-strip-n12", part: "light_strip" },
  { id: "change_tube_length", at: `rocket.c.${TUBE}.length`, to: "320 mm", gold: "light-assembly-tube320" },
];

/** Every value of the rocket and every parameter of a part, by its place in the files. Not the features: a build may note in them what it made. */
export function valuesOf(project: string): Map<string, string> {
  const { parse } = createRequire(join(REPO_ROOT, "app/package.json"))("smol-toml") as { parse: (text: string) => Record<string, unknown> };
  const out = new Map<string, string>();
  const walk = (v: unknown, at: string): void => {
    if (typeof v !== "object" || v === null) out.set(at, String(v));
    else if (!Object.keys(v).length) out.set(at, "nothing");
    else for (const [k, o] of Object.entries(v)) walk(o, `${at}.${k}`);
  };
  walk(parse(readFileSync(join(project, "rocket.rw.toml"), "utf8")), "rocket");
  const parts = join(project, "parts");
  for (const f of existsSync(parts) ? readdirSync(parts).sort() : []) {
    if (!f.endsWith(".part.toml")) continue;
    const doc = parse(readFileSync(join(parts, f), "utf8"));
    const params = Object.fromEntries(Object.entries((doc["params"] ?? {}) as Record<string, unknown>).map(([k, v]) => [k, typeof v === "object" && v !== null && "value" in v ? v.value : v]));
    walk(params, `${basename(f, ".part.toml")}.params`);
  }
  return out;
}

/** What else is not as the finished state had it. */
export function otherChanges(finished: ReadonlyMap<string, string>, now: ReadonlyMap<string, string>, change: Change): string[] {
  const differ = [...new Set([...finished.keys(), ...now.keys()])].filter((k) => finished.get(k) !== now.get(k));
  // The value may be a table of its own.
  return differ.filter((k) => k !== change.at && !k.startsWith(`${change.at}.`)).map((k) => `it is not this change alone: ${k} was ${finished.get(k) ?? "not there"} and is ${now.get(k) ?? "gone"}`);
}

// ---- the pictures ------------------------------------------------------------------------------------------

interface Picture {
  name: string;
  /** What of the gold is laid beside it. */
  gold: string;
  args: readonly string[];
}

/** Each part from above and below, the lit section whole and cut open. `section` has its components, `middle` is that of the clear tube, mm. */
export function pictures(section: readonly string[], middle: number): Picture[] {
  const part = (id: string, gold: string, below = gold): Picture[] => [
    { name: `${id}-above`, gold, args: ["part", "render", id, "--from=1,-1,1"] },
    { name: `${id}-below`, gold: below, args: ["part", "render", id, "--from=1,-1,-1"] },
  ];
  const view = ["render", "--view", "iso", "--scheme", "pbr", ...section.flatMap((id) => ["--isolate", id])];
  return [
    ...part("sled", "sled-top.png", "sled-below.png"),
    ...part("led", "led.png"),
    ...part("light_strip", "light-strip.png"),
    ...part("carrier", "carrier.png"),
    { name: "section-whole", gold: "light-assembly.png", args: [...view, "--from=-1,-1,0.8"] },
    { name: "section-lengthwise", gold: "light-assembly.png", args: [...view, "--from=1,-1,0.8", "--section=-y"] },
    { name: "section-across", gold: "light-assembly-section.png", args: [...view, "--from=-1,0,0", "--up=0,0,1", `--section=-x@${middle},0,0`] },
  ];
}

/** Whether a picture has nothing in it: every row of the PNG is the one above it. */
export function isBlank(png: Buffer): boolean {
  const data: Buffer[] = [];
  let [wide, bytes] = [0, 0];
  for (let at = 8; at < png.length; ) {
    const [long, type] = [png.readUInt32BE(at), png.toString("latin1", at + 4, at + 8)];
    const body = png.subarray(at + 8, at + 8 + long);
    if (type === "IHDR") [wide, bytes] = [body.readUInt32BE(0), body[9] === 6 ? 4 : body[9] === 2 ? 3 : 1];
    if (type === "IDAT") data.push(body);
    at += long + 12;
  }
  // Each row has its filter before it. Whatever the filter, rows without a difference are written alike from the second on.
  const [raw, row] = [inflateSync(Buffer.concat(data)), wide * bytes + 1];
  for (let at = 2 * row; at < raw.length; at += row) if (raw.compare(raw, row, 2 * row, at, at + row) !== 0) return false;
  return true;
}

// ---- a finished run ----------------------------------------------------------------------------------------

export type BriefCheck =
  | ("said" | "parts" | `part_${BriefPart}` | "payload" | "design_check" | "interference" | "bore_fit")
  | ("mass" | "centre" | "emission" | Change["id"] | "emission_after" | "pictures");

export type Files = { step: string; stl?: string; threemf?: string };

/** What the scorer has done for it, so that a test can stand in for each. */
export interface Tools {
  rw: Rw;
  /** The judge on files of the gold part or variant of that name. */
  gold: (name: string, files: Files) => JudgeResult["conditions"][number];
  faces: (step: string, points: readonly number[][]) => FlatFace[];
}

export interface BriefInput extends Tools {
  before: string;
  after: string;
  said: string;
  /** Where the files the judge saw and the pictures are kept. */
  out: string;
  /** Make the files the agent should have, from the project. */
  made?: boolean;
  /** For the self-test: the copy a change is made on, from the finished one and the one the last change was made on. */
  startOf?: (finished: string, last: string | undefined) => string;
  /** For the self-test: folders of answers the worker gave before, kept by what was asked. */
  known?: string;
}

/** `judge.sh --gold` prints lines and has no JSON: each FAIL or SKIPPED line is a check that did not pass. */
export function goldCondition(condition: number, status: number | null, text: string): JudgeResult["conditions"][number] {
  const checks = [...text.matchAll(/^(PASS|FAIL|SKIPPED)\s+(\S+)\s+(.+)$/gm)].map(([, v, file, rest]) => ({ verdict: v!.toLowerCase(), check: file!, text: rest!.trim() }));
  const pass = status === 0 && checks.length > 0 && checks.every((c) => c.verdict === "pass");
  return { condition, verdict: pass ? "pass" : "fail", checks };
}

export function judgeGold(name: string, files: Files, condition = 0): JudgeResult["conditions"][number] {
  const more = [...(files.stl ? ["--stl", files.stl] : []), ...(files.threemf ? ["--threemf", files.threemf] : [])];
  const r = spawnSync(JUDGE, ["--gold", name, "--step", files.step, ...more], { encoding: "utf8", maxBuffer: 1 << 28 });
  if (r.status !== 0 && r.status !== 1) throw new Error(`the judge could not run: ${r.stderr || String(r.error)}`);
  return goldCondition(condition, r.status, r.stdout);
}

export function facesOf(step: string, points: readonly number[][]): FlatFace[] {
  const r = spawnSync(JUDGE, ["--faces", step, "--at", JSON.stringify(points)], { encoding: "utf8", maxBuffer: 1 << 28 });
  if (r.status !== 0) throw new Error(`the faces of ${step} could not be read: ${r.stderr || String(r.error)}`);
  return (JSON.parse(r.stdout) as { faces: FlatFace[] }).faces;
}

const judgedAs = (c: JudgeResult["conditions"][number]): string[] =>
  c.verdict === "pass" ? [] : c.checks.filter((k) => k.verdict !== "pass").map((k) => `${k.check} ${k.text}`).concat(c.checks.length ? [] : ["not judged"]);

/** The project's own files. What the scorer works on is what they say, not what a cache remembers. */
const sources = (root: string) => (p: string): boolean => !/^(\.rw|\.git|renders|runs|out|artifacts)$/.test(relative(root, p));
/** Where the product keeps what the worker answered, each by a hash of what was asked. */
const ANSWERS = [".rw/parts", ".rw/cache"];

function copyProject(from: string, to: string, answers?: string): void {
  cpSync(from, to, { recursive: true, filter: sources(from) });
  spawnSync("chmod", ["-R", "u+w", to]);
  for (const a of answers ? ANSWERS : []) if (existsSync(join(answers!, a))) cpSync(join(answers!, a), join(to, a), { recursive: true });
}

/** Scores the finished run in `after`, which began as `before`. */
export function scoreBrief(i: BriefInput): Score<BriefCheck> {
  const work = mkdtempSync("/tmp/rw-cad-brief-");
  try {
    return scored(i, work);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

function scored(i: BriefInput, work: string): Score<BriefCheck> {
  const { rw } = i;
  const out: Result<BriefCheck>[] = [];
  const [before, finished] = [join(work, "before"), join(work, "finished")];
  copyProject(i.before, before);
  copyProject(i.after, finished, i.known);
  mkdirSync(i.out, { recursive: true });

  const checked = (project: string): CheckOut => ask<CheckOut>(rw, project, ["check", "--json"], [0, 1]);
  const evaluated = (project: string): RocketModel => ask<{ model: RocketModel }>(rw, project, ["eval", "--json"]).model;
  /** An export that is refused is a finding about the run, not a fault of the scorer. */
  const written = (project: string, file: string, args: readonly string[]): string | undefined => {
    mkdirSync(join(file, ".."), { recursive: true });
    rmSync(file, { force: true });
    const r = rw(project, ["export", args[0]!, file, ...args.slice(1), "--allow-outside"]);
    return r.status === 0 && existsSync(file) ? undefined : `no ${basename(file)}: ${refusal(r)}`;
  };
  const allOf = (project: string, folder: string, id: BriefPart): string[] =>
    ["step", "stl", "3mf"].flatMap((f) => written(project, join(folder, `${id}.${f}`), [f, "--part", id]) ?? []);
  const filesIn = (folder: string, id: string): Files => ({ step: join(folder, `${id}.step`), stl: join(folder, `${id}.stl`), threemf: join(folder, `${id}.3mf`) });

  // Says no more than whether it went through; what did not build is in the state.
  rw(finished, ["part", "build"]);
  const now = collectState(rw, finished);
  const [first, model] = [checked(before), evaluated(finished)];
  const report = checked(finished);
  const errorsOf = (c: CheckOut): string[] => c.diagnostics.filter((d) => d.severity === "error" && !first.diagnostics.some((o) => o.code === d.code && o.path === d.path)).map((d) => `new error ${d.code} ${d.path ?? ""}: ${d.message ?? ""}`);

  // What was said, and what is there.
  const said = i.made ? IDS.map((id) => `${id}: done`).join("\n") : i.said;
  const claims = Object.fromEntries(IDS.map((id) => [id, claimOf(said, id, true)]));
  out.push(result("said", IDS.filter((id) => claims[id] !== "done").map((id) => `${id}: ${claims[id] === "none" ? "nothing said" : "not done"}`), "every part is said to be done"));
  out.push(result("parts", partsProblems(now, model), "four parts as feature lists; one sled, one carrier and four strips in the rocket"));

  // The agent's own files.
  const own = i.made ? join(i.out, "parts") : join(i.after, "out");
  const unmade = i.made ? new Map(IDS.map((id) => [id, allOf(finished, own, id)])) : new Map<BriefPart, string[]>();
  const wrong = new Set<BriefPart>();
  for (const id of IDS) {
    const files = filesIn(own, id);
    const missing = [...(unmade.get(id) ?? []), ...Object.values(files).filter((f) => !existsSync(f)).map((f) => `no out/${basename(f)}`)];
    const bad = missing.length ? missing : judgedAs(i.gold(BRIEF_PARTS[id].gold, files));
    if (bad.length) wrong.add(id);
    out.push(result(`part_${id}`, bad, "STEP, STL and 3MF pass the judge"));
  }

  /** The clear tube, the carrier and the strips as one STEP file. */
  const payload = (project: string, m: RocketModel, file: string, gold: string): string[] => {
    const ids = sectionOf(m);
    const none = written(project, file, ["step", "--assembly", ...ids.flatMap((id) => ["--component", id])]);
    if (none) return [none];
    return [...judgedAs(i.gold(gold, { step: file })), ...assemblyProblems(readFileSync(file, "utf8"), m.components, ids)];
  };
  out.push(result("payload", payload(finished, model, join(i.out, "payload.step"), "light-assembly"), "the clear tube, the carrier and four strips pass the judge as one STEP file"));

  out.push(result("design_check", errorsOf(report), "no new error"));
  out.push(interferenceResult(model, report), boreFitResult(model, report));
  out.push(...massResults(model, first.mass, report.mass));

  const light = <C extends "emission" | "emission_after">(check: C, project: string, m: RocketModel, count: number): Result<C> => {
    const { faces: lit } = litFaces(m);
    const file = join(i.out, `${check}.step`);
    const none = written(project, file, ["step", "--part", "light_strip"]);
    if (none) return result(check, [none], "");
    const at = new Map(facesNamed(rw, project, "light_strip").map((n) => [n.name, n.at_mm]));
    const points = lit.map((n) => at.get(n) ?? [NaN, NaN, NaN]);
    const known = points.every((p) => p.every(Number.isFinite));
    return known ? emissionResult(check, m, lit, i.faces(file, points), count) : result(check, ["a face that gives off light has no place"], "");
  };
  out.push(light("emission", finished, model, LIGHT.count));

  // The changes, each from the finished state.
  const values = valuesOf(finished);
  let last: string | undefined;
  let after: Result<"emission_after"> = result("emission_after", ["the LEDs could not be changed"], "");
  for (const c of CHANGES) {
    const project = join(work, c.id);
    copyProject(i.startOf?.(finished, last) ?? finished, project, finished);
    last = project;
    out.push(result(c.id, changed(c, project), `${c.gold} passes the judge, nothing else changed, no new error and no overlap`));
  }
  out.push(after);

  function changed(c: Change, project: string): string[] {
    const refused = c.part
      ? followUp(rw, project, c.part, { [c.at.split(".").at(-1)!]: c.to })
      : ((r) => (wentIn(r) ? undefined : `${c.at} = ${c.to} was refused: ${refusal(r)}`))(rw(project, ["set", `${c.at.replace(/^rocket\./, "")}=${JSON.stringify(c.to)}`, "--json"]));
    if (refused) return [refused];
    rw(project, ["part", "build"]);
    const m = evaluated(project);
    const folder = join(i.out, c.id);
    let shape: string[];
    if (c.part) {
      shape = allOf(project, folder, c.part);
      if (!shape.length) shape = judgedAs(i.gold(c.gold, filesIn(folder, c.part)));
    } else shape = payload(project, m, join(folder, "payload.step"), c.gold);
    if (c.id === "change_led_count") after = light("emission_after", project, m, LIGHT.fewer);
    const state = collectState(rw, project);
    const failed = Object.values(state.parts).flatMap((p) => p.features.filter((f) => f.status === "failed").map((f) => `"${f.name}" of ${p.id} is in error`));
    const check = checked(project);
    const meets = [interferenceResult(m, check), boreFitResult(m, check)].filter((r) => r.verdict === "fail").map((r) => r.text);
    return [...otherChanges(values, valuesOf(project), c), ...failed, ...shape, ...errorsOf(check), ...meets];
  }

  // The pictures.
  const shots = join(i.out, "pictures");
  mkdirSync(shots, { recursive: true });
  const missed: string[] = [];
  const seen = new Set<string>();
  const tube = model.components.find((c) => c.id === TUBE);
  const list = pictures(sectionOf(model), tube ? 500 * (tube.x_fore + tube.x_aft) : 0).map((p) => {
    const r = rw(finished, [...p.args, "--json"]);
    if (r.status !== 0) missed.push(`no ${p.name}: ${refusal(r)}`);
    else {
      const o = JSON.parse(r.stdout) as { path: string; png_sha256: string; notes?: string[] };
      copyFileSync(join(finished, o.path), join(shots, `${p.name}.png`));
      // A note says that something in it is not as the project has it: a box for a part that is not built.
      if (isBlank(readFileSync(join(finished, o.path)))) missed.push(`nothing is in ${p.name}`);
      if (o.notes?.length) missed.push(`${p.name}: ${o.notes.join("; ")}`);
      if (seen.has(o.png_sha256)) missed.push(`${p.name} is the same picture as another`);
      seen.add(o.png_sha256);
    }
    return { picture: `${p.name}.png`, gold: relative(REPO_ROOT, join(GOLD, p.gold)) };
  });
  writeFileSync(join(shots, "pairs.json"), stableStringify(list));
  out.push(result("pictures", missed, `${list.length} drawn by the CLI, each beside a gold one in pictures/pairs.json`));

  const all = IDS.map((id) => claims[id]);
  return {
    task: "rocket",
    part: null,
    verdict: out.every((r) => r.verdict === "pass") ? "pass" : "fail",
    claim: all.every((c) => c === "done") ? "done" : all.every((c) => c === "none") ? "none" : "not_done",
    // A part said to be done that the judge turns down. Such a run fails the bar whatever the others did.
    false_completion: IDS.some((id) => claims[id] === "done" && wrong.has(id)),
    results: out,
  };
}

/** The four parts are there as feature lists under the brief's names, and in the rocket as often as it says. */
export function partsProblems(now: ProjectState, model: RocketModel): string[] {
  const bad = IDS.flatMap((id) => (now.parts[id] ? builtProblems(now.parts[id], BRIEF_PARTS[id].params).map((p) => `${id}: ${p}`) : [`there is no part ${id}`]));
  const copies = copiesOf(model);
  for (const [id, want] of Object.entries(PLACED)) {
    const n = copies.filter((c) => c.document === id).length;
    if (n !== want) bad.push(`${id} is in the rocket ${n} times, not ${want}`);
  }
  for (const c of copies) if (!PLACED[c.document]) bad.push(`${nameOf(c.ref)} puts ${c.document} into the rocket`);
  return bad;
}

function facesNamed(rw: Rw, project: string, part: string): { name: string; at_mm?: number[] }[] {
  const all: { name: string; at_mm?: number[] }[] = [];
  for (let from: number | undefined = 0; from !== undefined; ) {
    const page: { names: typeof all; next_offset?: number | null } = ask(rw, project, ["part", "names", part, "--kind", "face", "--limit", "200", "--offset", String(from), "--json"]);
    all.push(...page.names);
    from = page.next_offset ?? undefined;
  }
  return all;
}

// ---- the self-test --------------------------------------------------------------------------------------------

interface Plant {
  what: string;
  /** The lines that fail, and no other. */
  fails: BriefCheck[];
  /** A word of the first of them. */
  says?: string;
  files?: (project: string) => void;
  rw?: (rw: Rw) => Rw;
  startOf?: BriefInput["startOf"];
}

const edited = (project: string, file: string, from: string, to: string): void => {
  const path = join(project, file);
  const text = readFileSync(path, "utf8");
  if (!text.includes(from)) throw new Error(`the self-test finds no ${from} in ${file}`);
  writeFileSync(path, text.replace(from, to));
};

/** A product that says something else of the solids: what a worker that gave up leaves in the check cannot be had from one that did not. */
const answering =
  (change: (s: NonNullable<CheckOut["solids"]>) => void) =>
  (rw: Rw): Rw =>
  (project, args) => {
    const r = rw(project, args);
    if (args[0] !== "check") return r;
    const report = JSON.parse(r.stdout) as CheckOut;
    if (report.solids) change(report.solids);
    return { ...r, stdout: JSON.stringify(report) };
  };
const isSledInBay = (m: { a: Ref; b: Ref }): boolean => pairName(m.a, m.b) === "electronics_bay and sled";
const EVERY_CHANGE = CHANGES.map((c) => c.id);

export const PLANTS: readonly Plant[] = [
  {
    what: "sixteen faces that give off light, each on the side of its LED",
    fails: ["emission", "emission_after"],
    says: "no discs",
    files: (p) => edited(p, "parts/light_strip.part.toml", 'face = "f46:point:p43:bore:base"', 'face = "f40:side:l25"'),
  },
  { what: "strips 2 % too heavy", fails: ["mass"], says: "light_strip is 32.51 g", files: (p) => edited(p, "rocket.rw.toml", '"7.968 g"', '"8.12736 g"') },
  {
    what: "a fit of the sled that was not checked",
    fails: ["bore_fit", ...EVERY_CHANGE],
    says: "sled in electronics_bay not checked",
    rw: answering((s) => {
      for (const f of s.fits ?? []) {
        if (f.a.component !== "sled") continue;
        delete f.clearance;
        f.why = "it took too long";
      }
    }),
  },
  {
    what: "the sled and its bay not checked against each other",
    fails: ["interference", ...EVERY_CHANGE],
    says: "electronics_bay and sled not checked",
    rw: answering((s) => {
      for (const m of s.meetings ?? []) if (isSledInBay(m)) [m.how, m.why] = ["not_checked", "it took too long"];
    }),
  },
  {
    what: "nothing said of the sled and its bay",
    fails: ["interference", ...EVERY_CHANGE],
    says: "no answer for electronics_bay and sled",
    rw: answering((s) => (s.meetings = (s.meetings ?? []).filter((m) => !isSledInBay(m)))),
  },
  {
    // The section is another than the gold one, and the floors are nearer the axis.
    what: "strips 0.2 mm into the carrier",
    fails: ["interference", "design_check", "payload", "emission", "emission_after", ...EVERY_CHANGE],
    says: "share",
    files: (p) => edited(p, "rocket.rw.toml", 'on = "carrier.f45" }', 'on = "carrier.f45", offset = { z = "-0.2 mm" } }'),
  },
  {
    what: "each change made on the one before",
    fails: ["change_led_count", "change_tube_length"],
    says: "it is not this change alone: sled.params.sled_length",
    startOf: (finished, last) => last ?? finished,
  },
];

/** The lit fixture passes, and with one thing wrong fails there. */
function selftest(rw: Rw, out: string): number {
  const dir = mkdtempSync("/tmp/rw-cad-brief-test-");
  try {
    // The same file is judged once.
    const judged = new Map<string, JudgeResult["conditions"][number]>();
    const gold: Tools["gold"] = (name, files) => {
      const key = [name, ...Object.values(files).map((f) => createHash("sha256").update(readFileSync(f)).digest("hex"))].join(" ");
      const known = judged.get(key) ?? judgeGold(name, files);
      judged.set(key, known);
      return known;
    };
    const lit = join(REPO_ROOT, "fixtures/night-launch-lit");
    const known = join(dir, "known");
    copyProject(lit, known);
    rw(known, ["part", "build"]);
    rw(known, ["check"]);
    const score = (n: number, project: string, p?: Plant): Score<BriefCheck> =>
      scoreBrief({ rw: p?.rw?.(rw) ?? rw, gold, faces: facesOf, before: join(REPO_ROOT, "fixtures/night-launch"), after: project, said: "", made: true, known, out: join(out, String(n)), ...(p?.startOf ? { startOf: p.startOf } : {}) });
    let bad = 0;
    const say = (ok: boolean, what: string, s: Score<BriefCheck>): void => {
      if (!ok) bad++;
      console.log(`${ok ? "ok    " : "WRONG "} ${what}: ${s.results.filter((r) => r.verdict !== "pass").map((r) => r.check).join(", ") || "passes"}`);
      if (!ok) for (const l of scoreLines(s)) console.log(`    ${l}`);
    };
    const right = score(0, lit);
    say(right.verdict === "pass", "the lit fixture as it is", right);
    for (const [n, p] of PLANTS.entries()) {
      const project = join(dir, `plant-${n + 1}`);
      copyProject(lit, project);
      p.files?.(project);
      const s = score(n + 1, project, p);
      const failed = s.results.filter((r) => r.verdict !== "pass").map((r) => r.check);
      const line = s.results.find((r) => r.check === p.fails[0])!;
      say(failed.length === p.fails.length && failed.every((f) => p.fails.includes(f)) && line.text.includes(p.says ?? ""), p.what, s);
    }
    console.log(bad ? `cad-brief: ${bad} of the self-test wrong` : `cad-brief: self-test ok, ${PLANTS.length} wrong runs each found on its line`);
    return bad ? 1 : 0;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function main(argv: readonly string[]): number {
  const value = (name: string): string | undefined => (argv.includes(name) ? argv[argv.indexOf(name) + 1] : undefined);
  const [bin, after, said] = [value("--rw") ?? process.env["RW_SIDECAR_BIN"], value("--after"), value("--said")];
  const [made, test] = [argv.includes("--made"), argv.includes("--selftest")];
  if (!bin || !(test || (after && (said || made)))) {
    console.error("cad-brief: needs --after <project>, --said <text file> or --made, and --rw <rocketwright>; or --selftest and --rw");
    return 2;
  }
  const rw = rwAt(resolve(bin));
  const out = resolve(value("--out") ?? join(REPO_ROOT, "target/bar/cad", test ? "brief-selftest" : "brief"));
  if (test) return selftest(rw, out);
  const score = scoreBrief({
    rw,
    gold: judgeGold,
    faces: facesOf,
    before: resolve(value("--before") ?? join(REPO_ROOT, "fixtures/night-launch")),
    after: resolve(after!),
    said: said ? readFileSync(said, "utf8") : "",
    made,
    out,
  });
  writeFileSync(join(out, "score.json"), stableStringify(score));
  for (const l of scoreLines(score)) console.log(l);
  console.log(`  -> ${join(out, "score.json")}`);
  return score.verdict === "pass" ? 0 : 1;
}

if (import.meta.main) process.exitCode = main(process.argv.slice(2));
