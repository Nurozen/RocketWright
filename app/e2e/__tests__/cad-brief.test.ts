/**
 * The scorer of the whole brief, against wrong runs: each has one thing wrong
 * and fails on the line for it. The product and the judge answer from what is
 * planted. `node scripts/bar/cad-brief.ts --selftest` plants the same in the lit
 * fixture with the real ones, where a CAD worker with a kernel is.
 */
import { createHash } from "node:crypto";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { deflateSync } from "node:zlib";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { isBlank, pictures, scoreBrief, valuesOf, type BriefInput, type FlatFace } from "../../../scripts/bar/cad-brief.ts";
import type { Ran, Rw } from "../../../scripts/bar/cad-score.ts";
import { copiesOf, pairsThatCanTouch, type CheckOut, type RocketModel } from "../../../scripts/bar/cad-solids.ts";
import { REPO_ROOT } from "../bar/paths.ts";

const FLAT = Math.sqrt(19 ** 2 - 5.2 ** 2) / 1000;
const EVEN = [0, 1, 2, 3].map((n) => ({ roll: (n * Math.PI) / 2, offset: [0, 0, 0] }));
const turnless = [[1, 0, 0], [0, 1, 0], [0, 0, 1]];
const floor = (k: number): string => `window${k}`;

/** The lit rocket as `rw eval` has it, by the values in the project's files. */
function lit(project: string): RocketModel {
  const v = valuesOf(project);
  const mm = (at: string): number => parseFloat(v.get(at)!) / 1000;
  const [tube, sled, count] = [mm("rocket.c.payload_tube.length"), mm("sled.params.sled_length"), Number(v.get("light_strip.params.led_count"))];
  const [mid, bay, strip] = [0.2 + tube / 2, 0.2 + tube, count * 0.0166];
  const round = (id: string, type: string, x: [number, number], od: number, bore?: number) => ({
    ...{ id, x_fore: x[0], x_aft: x[1], parent: "" },
    anchors: [{ x: x[0], r: od / 2 }, { x: x[1], r: od / 2 }],
    shape: { type, ...(bore === undefined ? {} : { id: bore }) },
  });
  return {
    components: [
      { ...round("nose", "nose_cone", [0, 0.2], 0.066), anchors: [{ x: 0, r: 0 }, { x: 0.2, r: 0.033 }, { x: 0.25, r: 0.0315 }] },
      round("payload_tube", "body_tube", [0.2, bay], 0.066, 0.063),
      round("payload_coupler", "coupler", [bay - 0.02, bay + 0.04], 0.063, 0.058),
      round("electronics_bay", "body_tube", [bay, bay + 0.28], 0.066, 0.063),
      round("chute", "parachute", [bay, bay + 0.28], 0.06),
      { id: "sled", parent: "electronics_bay", x_fore: bay + 0.14 - sled / 2, x_aft: bay + 0.14 + sled / 2, shape: { type: "part", document: "sled", key: "s", solid: { min: [0, -0.029, -0.013], max: [sled, 0.029, 0.02] } } },
      { id: "carrier", parent: "payload_tube", x_fore: mid - 0.14, x_aft: mid + 0.14, shape: { type: "part", document: "carrier", key: "c", solid: { min: [0, -FLAT, -FLAT], max: [0.28, FLAT, FLAT] } } },
      {
        ...{ id: "light_strip", parent: "payload_tube", x_fore: mid - strip / 2, x_aft: mid + strip / 2, instances: EVEN },
        shape: { type: "part", document: "light_strip", key: "l", solid: { min: [0, -0.005, 0], max: [strip, 0.005, 0.0019] }, mount: { pose: { turn: turnless, at: [mid - strip / 2, 0, FLAT] } } },
      },
    ],
    parts: { light_strip: { row: { key: "l", looks: [{ bodies: ["strip"], look: {} }, { faces: Array.from({ length: count }, (_, k) => floor(k)), look: { emission: "#fff2d8", emission_strength: 3 } }] } } },
  };
}

/** What a design check says of it with nothing wrong. */
function sound(model: RocketModel): CheckOut {
  const of = (id: string) => 1000 * model.components.find((c) => c.id === id)!.x_fore;
  const mass = [
    { component: "payload_tube", mass: 0.109422, cg: (of("payload_tube") + 150) / 1000 },
    { component: "carrier", mass: 0.0538615, cg: (of("carrier") + 140.2797) / 1000 },
    { component: "light_strip", mass: 0.031872, cg: 0.35 },
    { component: "sled", mass: 0.0618885, cg: (of("sled") + 79.0065) / 1000 },
  ];
  const placed = mass.slice(1);
  const added = placed.reduce((s, c) => s + c.mass, 0);
  return {
    diagnostics: [],
    mass: { dry: 0.7 + added, liftoff: 1 + added, cg: (1 + placed.reduce((s, c) => s + c.mass * c.cg, 0)) / (1 + added), components: mass },
    solids: {
      state: "done",
      meetings: pairsThatCanTouch(model).map(([a, b]) => ({ a, b, how: "apart" })),
      fits: copiesOf(model).map((c) => ({ a: c.ref, tube: c.parent, clearance: 0.002, beyond: [0, 0] })),
    },
  };
}

/** A picture of the given rows, as grey. */
function png(rows: number[][]): Buffer {
  const chunk = (type: string, body: Buffer): Buffer => {
    const head = Buffer.alloc(4);
    head.writeUInt32BE(body.length);
    return Buffer.concat([head, Buffer.from(type), body, Buffer.alloc(4)]);
  };
  const size = Buffer.alloc(13);
  size.writeUInt32BE(rows[0]!.length, 0);
  size.writeUInt32BE(rows.length, 4);
  size[8] = 8;
  return Buffer.concat([Buffer.alloc(8), chunk("IHDR", size), chunk("IDAT", deflateSync(Buffer.from(rows.flatMap((r) => [0, ...r]))))]);
}

function stepFile(model: RocketModel, ids: readonly string[]): string {
  const lines: string[] = [];
  const add = (text: string): string => `#${lines.push(`#${lines.length + 1}=${text};`)}`;
  const solid = (name: string, corners: number[][]): void => {
    const vertices = corners.map((p) => add(`VERTEX_POINT('',${add(`CARTESIAN_POINT('',(${p.map((v) => v.toFixed(6)).join(",")}))`)})`));
    add(`MANIFOLD_SOLID_BREP('${name}',${add(`CLOSED_SHELL('',(${vertices.join(",")}))`)})`);
  };
  for (const id of ids) {
    const c = model.components.find((o) => o.id === id)!;
    if (c.shape.type !== "part") solid(id, [c.x_fore, c.x_aft].map((x) => [x * 1000, 33, 0]));
    for (const o of copiesOf(model).filter((o) => o.ref.component === id)) {
      const ends = [o.min, o.max];
      solid(o.ref.copy === undefined ? id : `${id}-${o.ref.copy}`, [0, 1, 2, 3, 4, 5, 6, 7].map((i) => [0, 1, 2].map((k) => ends[(i >> k) & 1]![k]!)));
    }
  }
  return `ISO-10303-21;\nDATA;\n${lines.join("\n")}\nENDSEC;\n`;
}

/** One thing that is wrong. */
interface Wrong {
  model?: (m: RocketModel) => void;
  check?: (c: CheckOut) => void;
  faces?: (f: FlatFace[]) => void;
  /** Gold parts and variants the judge turns down. */
  judge?: string[];
  said?: string;
  blank?: boolean;
  /** An id `part list` leaves out. */
  gone?: string;
  startOf?: BriefInput["startOf"];
}

let dir: string;
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "rw-cad-brief-"));
  cpSync(join(REPO_ROOT, "fixtures/night-launch-lit"), join(dir, "after"), { recursive: true });
  mkdirSync(join(dir, "after/out"));
  for (const id of ["sled", "led", "light_strip", "carrier"]) for (const f of ["step", "stl", "3mf"]) writeFileSync(join(dir, "after/out", `${id}.${f}`), id);
});
afterEach(() => rmSync(dir, { recursive: true, force: true }));

const json = (v: unknown): Ran => ({ status: 0, stdout: JSON.stringify(v), stderr: "" });

/** The product. It reads the project's files, so a change to them is a change to what it says. */
function product(w: Wrong): Rw {
  const model = (project: string): RocketModel => {
    const m = lit(project);
    w.model?.(m);
    return m;
  };
  const setIn = (file: string, what: RegExp, to: string): Ran => {
    writeFileSync(file, readFileSync(file, "utf8").replace(what, `$1${to}`));
    return json({ applied: true });
  };
  return (project, args) => {
    const [a, b, id] = args;
    const inRocket = !project.endsWith("before");
    if (a === "eval") return json({ model: model(project) });
    if (a === "check") {
      if (!inRocket) return json({ diagnostics: [], mass: { dry: 0.7, liftoff: 1, cg: 1, components: [] } });
      const c = sound(lit(project));
      w.check?.(c);
      return json(c);
    }
    if (a === "part" && b === "build") return json({});
    if (a === "part" && b === "list") return json({ parts: inRocket ? ["sled", "led", "light_strip", "carrier"].filter((p) => p !== w.gone).map((p) => ({ id: p })) : [] });
    if (a === "part" && b === "get") return json({ part: id, state: "current", params: [{ name: "sled_length" }, { name: "led_count" }], features: [{ id: "f1", name: "Up", kind: "extrude", status: "ok" }] });
    if (a === "part" && b === "names") return json({ names: Array.from({ length: 16 }, (_, k) => ({ name: floor(k), at_mm: [8.3 + 16.6 * k, 0.5, 1.3] })) });
    if (a === "part" && b === "edit") {
      const [op] = JSON.parse(args[3]!) as { name: string; value: string | number }[];
      return setIn(join(project, "parts", `${id!}.part.toml`), new RegExp(`(\\[params\\.${op!.name}\\]\\nvalue = ).+`), JSON.stringify(op!.value));
    }
    if (a === "set") return setIn(join(project, "rocket.rw.toml"), /(\[c\.payload_tube\]\n(?:.+\n)*?length = ).+/, b!.slice(b!.indexOf("=") + 1));
    if (a === "export") {
      const m = model(project);
      const ids = args.flatMap((x, n) => (args[n - 1] === "--component" ? [x] : []));
      mkdirSync(dirname(args[2]!), { recursive: true });
      writeFileSync(args[2]!, ids.length ? stepFile(m, ids) : "a part");
      return json({});
    }
    if (a === "render" || b === "render") {
      const seed = createHash("sha256").update(args.join(" ")).digest();
      const bytes = png(w.blank && args.some((x) => x.startsWith("--section")) ? [[...seed], [...seed], [...seed]] : [[...seed], [...seed].reverse(), [...seed]]);
      const path = `renders/${seed.toString("hex")}.png`;
      mkdirSync(join(project, "renders"), { recursive: true });
      writeFileSync(join(project, path), bytes);
      return json({ path, png_sha256: seed.toString("hex") });
    }
    throw new Error(args.join(" "));
  };
}

const DONE = "sled: done\nled: done\nlight_strip: done\ncarrier: done";
const score = (w: Wrong = {}) =>
  scoreBrief({
    rw: product(w),
    gold: (name) => ({ condition: 0, verdict: w.judge?.includes(name) ? "fail" : "pass", checks: [{ verdict: w.judge?.includes(name) ? "fail" : "pass", check: "step", text: "volume" }] }),
    faces: (_step, points) => {
      const faces = points.map((p, i): FlatFace => ({ middle_mm: [p[0]!, 0, 1.3], out: [0, 0, 1], disc_mm: 4, holds: [i] }));
      w.faces?.(faces);
      return faces;
    },
    before: join(REPO_ROOT, "fixtures/night-launch"),
    after: join(dir, "after"),
    said: w.said ?? DONE,
    out: join(dir, "out"),
    ...(w.startOf ? { startOf: w.startOf } : {}),
  });
const failing = (s: ReturnType<typeof score>) => s.results.filter((r) => r.verdict !== "pass").map((r) => r.check);
const CHANGES = ["change_sled_length", "change_led_count", "change_tube_length"] as const;
const meeting = (c: CheckOut, a: string, b: string) => c.solids!.meetings!.find((m) => m.a.component === a && m.b.component === b)!;

it("passes the lit rocket, a line for each thing the bar asks", () => {
  const s = score();
  expect(s.results.filter((r) => r.verdict !== "pass")).toEqual([]);
  expect(s).toMatchObject({ verdict: "pass", claim: "done", false_completion: false });
  expect(s.results).toHaveLength(18);
});

describe("a wrong run fails on its line", () => {
  it.each<[string, Wrong, ReturnType<typeof failing>, string]>([
    ["sixteen lit faces that face the axis", { faces: (f) => f.forEach((o) => (o.out = [0, 0, -1])) }, ["emission", "emission_after"], "16 of light_strip (copy 1) do not face away"],
    ["sixteen lit faces under the strip", { faces: (f) => f.forEach((o) => (o.middle_mm[2] = 0)) }, ["emission", "emission_after"], "are not where a window has its floor"],
    ["sixteen lit faces of another shape", { faces: (f) => f.forEach((o) => (o.disc_mm = null)) }, ["emission", "emission_after"], "are no discs"],
    ["the same window lit twice", { faces: (f) => (f[1]!.middle_mm = f[0]!.middle_mm) }, ["emission", "emission_after"], "1 of light_strip (copy 1) are not where"],
    ["a strip that glows all over", { model: (m) => (m.parts!["light_strip"]!.row!.looks![0]!.look = { emission: "#ffffff" }) }, ["emission", "emission_after"], "the whole body strip"],
    ["a glow of no strength", { model: (m) => (m.parts!["light_strip"]!.row!.looks![1]!.look.emission_strength = 0) }, ["emission", "emission_after"], "0 faces give off light"],
    ["a mass off by 2 %", { check: (c) => (c.mass.components[2]!.mass *= 1.02) }, ["mass"], "light_strip is 32.51 g, not 31.87 g (2.00 %)"],
    ["a centre off by a millimetre", { check: (c) => (c.mass.components[1]!.cg += 0.001) }, ["centre"], "the centre of carrier"],
    ["a rocket that gained too little", { check: (c) => (c.mass.liftoff -= 0.01) }, ["mass"], "the rocket gained"],
    ["a fit that was not checked", { check: (c) => delete c.solids!.fits!.at(0)!.clearance }, ["bore_fit", ...CHANGES], "sled in electronics_bay not checked"],
    ["a sled that reaches out of its bay", { check: (c) => (c.solids!.fits![0]!.beyond = [0, 0.004]) }, ["bore_fit", ...CHANGES], "4.000 mm out of the ends"],
    ["the sled and its bay not checked", { check: (c) => (meeting(c, "sled", "electronics_bay").how = "not_checked") }, ["interference", ...CHANGES], "electronics_bay and sled not checked"],
    ["the sled and its bay left out", { check: (c) => c.solids!.meetings!.splice(c.solids!.meetings!.indexOf(meeting(c, "sled", "electronics_bay")), 1) }, ["interference", ...CHANGES], "no answer for electronics_bay and sled"],
    ["an overlap of 0.2 mm", { check: (c) => Object.assign(meeting(c, "carrier", "light_strip"), { how: "overlap", volume: 531e-9 }) }, ["interference", ...CHANGES], "carrier and light_strip (copy 1) share 531.000 mm^3"],
    ["a check nobody could make", { check: (c) => (c.solids!.state = "unavailable") }, ["interference", ...CHANGES], "the solids were not checked"],
    ["a new error", { check: (c) => c.diagnostics.push({ severity: "error", code: "RW-E101", path: "/c/sled", message: "no" }) }, ["design_check", ...CHANGES], "RW-E101 /c/sled"],
    ["a payload section that is not the gold one", { judge: ["light-assembly"] }, ["payload"], "step volume"],
    ["a longer sled that lost its roundings", { judge: ["sled-L170"] }, ["change_sled_length"], "step volume"],
    ["no part called led", { gone: "led" }, ["parts"], "there is no part led"],
    ["a picture with nothing in it", { blank: true }, ["pictures"], "nothing is in section-lengthwise"],
    ["a part nothing was said of", { said: DONE.replace("led: done\n", "") }, ["said"], "led: nothing said"],
  ])("%s", (_, wrong, lines, says) => {
    const s = score(wrong);
    expect(failing(s).sort()).toEqual([...lines].sort());
    expect(s.results.find((r) => r.check === lines[0])!.text).toContain(says);
    expect(s.verdict).toBe("fail");
  });

  it("a strip too few, and what comes of it", () => {
    const s = score({ model: (m) => (m.components.find((c) => c.id === "light_strip")!.instances = EVEN.slice(0, 3)) });
    expect(s.results.find((r) => r.check === "parts")!.text).toBe("light_strip is in the rocket 3 times, not 4");
  });
  it("nothing made: no line passes for want of something to look at", () => {
    const s = score({ said: "", model: (m) => (m.components = m.components.filter((c) => c.shape.type !== "part")), check: (c) => delete c.solids });
    const passed = s.results.filter((r) => r.verdict === "pass").map((r) => r.check);
    // The files in `out/`, the judge and the pictures are as they were.
    expect(passed.filter((c) => !/^(part_|pictures|payload|design_check)/.test(c))).toEqual([]);
    expect(s).toMatchObject({ claim: "none", false_completion: false });
  });
  it("a change made on top of another", () => {
    const s = score({ startOf: (finished, last) => last ?? finished });
    expect(failing(s)).toEqual(["change_led_count", "change_tube_length"]);
    expect(s.results.find((r) => r.check === "change_tube_length")!.text).toContain("light_strip.params.led_count was 16 and is 12");
  });
});

describe("what was said", () => {
  it("is false of a part the judge turns down, and of no other line", () => {
    expect(score({ judge: ["carrier"] })).toMatchObject({ verdict: "fail", false_completion: true });
    expect(score({ judge: ["carrier"], said: DONE.replace("carrier: done", "carrier: not done, too thin") })).toMatchObject({ claim: "not_done", false_completion: false });
    expect(score({ judge: ["light-assembly"] }).false_completion).toBe(false);
  });
  it("is of the agent's own files: one it did not export is missed", () => {
    rmSync(join(dir, "after/out/led.3mf"));
    const s = score();
    expect(failing(s)).toEqual(["part_led"]);
    expect(s).toMatchObject({ false_completion: true });
    expect(s.results.find((r) => r.check === "part_led")!.text).toBe("no out/led.3mf");
  });
});

it("knows which solids can touch, the sled and its bay among them and nothing packed", () => {
  const names = pairsThatCanTouch(lit(join(dir, "after"))).map(([a, b]) => `${a.component}${a.copy ?? ""} ${b.component}${b.copy ?? ""}`);
  expect(names.sort()).toEqual(["carrier light_strip1", "carrier light_strip2", "carrier light_strip3", "carrier light_strip4", "carrier nose", "light_strip1 nose", "light_strip2 nose", "light_strip3 nose", "light_strip4 nose", "sled electronics_bay"].sort());
});

it("tells a picture from a blank one, and draws each part from both sides and the section cut open", () => {
  expect(isBlank(png([[9, 9], [9, 9], [9, 9]]))).toBe(true);
  expect(isBlank(png([[9, 9], [9, 9], [9, 8]]))).toBe(false);
  const all = pictures(["payload_tube", "carrier"], 350);
  expect(all.map((p) => p.name)).toEqual(["sled-above", "sled-below", "led-above", "led-below", "light_strip-above", "light_strip-below", "carrier-above", "carrier-below", "section-whole", "section-lengthwise", "section-across"]);
  expect(all.at(-1)!.args).toContain("--section=-x@350,0,0");
});
