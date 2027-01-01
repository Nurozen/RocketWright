/**
 * The night-launch rocket with custom parts in it, as whole projects:
 * - `fixtures/night-launch-lit`: the sled in the electronics bay, the light
 *   carrier in the clear tube, and one light strip on each of the carrier's
 *   four flats, over its wire hole as in the build brief
 *   (`tests/bar/cad/lit-rocket/brief.md`). A single LED is there as a part and
 *   is not placed;
 * - `fixtures/night-launch-with-sled`: the sled alone.
 *
 * The rocket is `fixtures/night-launch`, the sled and the carrier are those of
 * `night-launch-parts.ts`, and the parts are put in with `part_place`. The part
 * lock is what a CAD worker with a kernel built, so the numbers are there on a
 * machine without one.
 *
 * A strip is mounted by its middle on a mate frame in the middle of the first
 * flat, and is there four times round the axis. So the strips stay in the
 * middle of the carrier with any number of LEDs, and both stay in the middle of
 * the tube at any length of it.
 *
 *   node scripts/fixtures/night-launch-lit.ts --rw <rocketwright>   writes both; needs a worker with a kernel
 *   ... --check [--rw <rocketwright>]                               nothing written; exit 1 on a difference.
 *         Without a rocketwright (or RW_SIDECAR_BIN) the committed text is read. With one
 *         the committed projects are read through it: every place, the numbers in
 *         the lock, and the structure of every part, which is also listed. With a
 *         kernel both are made again and compared, and every name is looked at.
 *   ... --check --judge                                             with a kernel; the bar's judge also looks at each part's STEP, STL and 3MF
 */
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import {
  carrier,
  EXPECTED,
  holes,
  mm,
  namelessProblems,
  numberProblems,
  Part,
  partText,
  report,
  ROCKET_DIR,
  shapeProblems,
  sourceOf,
  structureProblems,
  workerHere,
  type Expected,
  type PartGet,
} from "./night-launch-parts.ts";
import { assemblyProblems, shifted, swapped, type Placed } from "../bar/cad-score.ts";

const REPO_ROOT = resolve(import.meta.dirname, "../..");

// ---- the lights: the brief's dimensions, mm ---------------------------------------------

const LED = { pitch: 16.6, width: 10, thick: 0.3, package: 5, tall: 1.6, window: { d: 4, deep: 0.6 }, count: 16 };

/** One LED on its piece of strip, or `led_count` of them in a row, joined. */
function lights(strip: boolean): string {
  const L = LED;
  const part = new Part(
    strip
      ? { comment: "The LEDs of one side of the light carrier, as one solid. x runs along the strip,\nz up from its back.", name: "Light strip", description: "A strip of addressable LEDs that shines out of the round window of each." }
      : { comment: "One LED on its own piece of strip. x runs along the strip, z up from its back.", name: "LED light", description: "One addressable LED on its piece of strip." },
  );
  if (strip) part.param("led_count", String(L.count), "How many LEDs there are. The strip's length follows.", "count");
  part.param("led_pitch", mm(L.pitch), "From one LED to the next, and the length of each one's piece of strip.");
  const length = strip ? L.pitch * L.count : L.pitch;
  const up = (sketch: string, operation: "new_body" | "add", tall: number, from: number): string[] => [
    `profiles = { sketch = "${sketch}", pick = "material" }`,
    `operation = "${operation}"`,
    ...(operation === "add" ? ["bodies = []"] : []),
    'extent = "blind"',
    `distance = ${mm(tall)}`,
    "flip = false",
    `start_offset = ${mm(from)}`,
  ];

  const outline = part.sketch("Strip outline", '{ plane = "xy" }', 0, (s) => {
    const r = s.rectangle("Strip", [0, -L.width / 2], [length, L.width / 2]);
    s.hold("midpoint", "origin", r.l[3]!);
    s.size("Strip length", "length", [r.l[0]!], strip ? '"= params.led_count * params.led_pitch"' : '"= params.led_pitch"');
    s.size("Strip width", "length", [r.l[1]!], mm(L.width));
  });
  const back = part.feature("extrude", "Strip", up(outline, "new_body", L.thick, 0));
  const square = part.sketch("Package outline", '{ plane = "xy" }', 0, (s) => {
    const [middle, half] = [L.pitch / 2, L.package / 2];
    const r = s.rectangle("Package", [middle - half, -half], [middle + half, half]);
    const across = s.line(r.p[0]!, r.p[2]!, true);
    const center = s.point([middle, 0]);
    s.hold("midpoint", center, across.id);
    s.hold("coincident", center, "x_axis");
    s.hold("equal", r.l[0]!, r.l[1]!);
    s.size("Package middle from end", "distance", [center, "y_axis"], '"= params.led_pitch / 2"', "shortest");
    s.size("Package width", "length", [r.l[0]!], mm(L.package));
  });
  const pack = part.feature("extrude", "Package", up(square, "add", L.tall, L.thick));
  const top = part.feature("plane", "Window plane", ['by = "offset"', 'base = { plane = "xy" }', `offset = ${mm(L.thick + L.tall)}`, "flip = false"]);
  let at = "";
  const position = part.sketch("Window position", `{ plane = "${top}" }`, 0, (s) => {
    at = s.point([L.pitch / 2, 0]);
    s.hold("coincident", at, "x_axis");
    s.size("Window middle from end", "distance", [at, "y_axis"], '"= params.led_pitch / 2"', "shortest");
  });
  const window = part.feature("hole", "Window", holes([`${position}/${at}`], L.window.d, L.window.deep, true), "The light comes out of the floor of this recess.");
  if (strip) {
    part.feature("linear_pattern", "LEDs", [
      'of = "features"',
      `features = [\n  { feature = "${pack}" },\n  { feature = "${window}" },\n]`,
      'direction = { axis = "x" }',
      "flip = false",
      'count = "= params.led_count"',
      'spacing_is = "step"',
      'spacing = "= params.led_pitch"',
      "second = false",
    ]);
  }
  part.look(`{ body = "${back}", label = "The ${strip ? "strip" : "LED"}" }`, ['color = "#f2f0ea"', "roughness = 0.6"]);
  // The one that is drawn, and with it every copy.
  part.look(`{ face = "${window}:point:${at}:bore:base", label = "Floor of the ${strip ? "first " : ""}window" }`, ['color = "#ffffff"', 'emission = "#fff2d8"', "emission_strength = 3"]);
  return part.text();
}

// ---- the projects -----------------------------------------------------------------------

/** What `part_place` is told, for each component; its id is the part's. */
type Placement = Readonly<Record<string, unknown>> & { readonly part: string };

const SLED: Placement = { part: "sled", material: "petg", attach: { to: "electronics_bay.mid", at: "mid" }, appearance: { color: "#eceae4", roughness: 0.5 } };

interface Fixture {
  /** The comment `rocketwright.toml` starts with, and `rocket.rw.toml`'s. */
  about: string;
  parts: Record<string, () => string>;
  placed: readonly Placement[];
  /** What `rocketwright.toml` ends with. */
  settings?: string;
}

export const FIXTURES: Record<string, Fixture> = {
  "night-launch-lit": {
    about: "The night-launch rocket with its light: a carrier with four strips of LEDs in the\nclear payload section, and the electronics sled in the bay below.",
    settings: '\n# The thinnest web of the carrier is 0.77 mm.\n[cad]\nmin_wall = "0.7 mm"\n',
    parts: { sled: partText.sled, carrier: () => carrier(true), light_strip: () => lights(true), led: () => lights(false) },
    placed: [
      SLED,
      { part: "carrier", material: "petg", attach: { to: "payload_tube.mid", at: "mid" }, appearance: { color: "#5b6670", roughness: 0.6 } },
      // 0.2656 m of strip at 0.03 kg/m, the LEDs with it.
      { part: "light_strip", mass: "7.968 g", attach: { to: "payload_tube.mid" }, mount: { frame: "mid", on: "carrier.f45" }, instances: { count: 4, pattern: "radial" } },
    ],
  },
  "night-launch-with-sled": {
    about: "The night-launch rocket with its electronics sled in the bay, and an empty clear\npayload section.",
    parts: { sled: partText.sled },
    placed: [SLED],
  },
};

const LIT_EXPECTED: Record<string, Expected> = {
  sled: EXPECTED.sled,
  carrier: { ...EXPECTED.carrier, features: ["Tube", "Bore", "First flat", "Flats", "Strip seat", "First wire hole", "Wire holes"] },
  light_strip: {
    params: { led_count: 16, led_pitch: 16.6 },
    features: ["Strip outline", "Strip", "Package outline", "Package", "Window position", "Window", "LEDs"],
    dimensions: { "Strip outline": ["Strip length", "Strip width"], "Window position": ["Window middle from end"] },
    shapes: { "Strip outline": ["Strip"] },
    fillets: {},
    volume: 1316.163,
    size: [265.6, 10, 1.9],
  },
  led: {
    params: { led_pitch: 16.6 },
    features: ["Strip outline", "Strip", "Package outline", "Package", "Window position", "Window"],
    dimensions: { "Window position": ["Window middle from end"] },
    shapes: {},
    fillets: {},
    volume: 82.26,
    size: [16.6, 10, 1.9],
  },
};

const LOCK = "parts/parts.lock.toml";
const fixtureDir = (name: string): string => join(REPO_ROOT, "fixtures", name);
const partFile = (dir: string, id: string): string => join(dir, "parts", `${id}.part.toml`);

function rwIn(rw: string, project: string, args: readonly string[]): string {
  const r = spawnSync(rw, ["-C", project, ...args], { encoding: "utf8", maxBuffer: 1 << 28 });
  if (r.status !== 0) throw new Error(`rw ${args.join(" ")}: ${r.stderr || r.stdout || String(r.error)}`);
  return r.stdout;
}

/** What `rw check` finds. Without a kernel it says that the solids were not checked (RW-W158), and that alone is as it should be. */
function checkProblems(rw: string, project: string, kernel: boolean): string[] {
  const r = spawnSync(rw, ["-C", project, "check", "--json"], { encoding: "utf8", maxBuffer: 1 << 28 });
  if (!r.stdout) throw new Error(`rw check: ${r.stderr || String(r.error)}`);
  const { diagnostics } = JSON.parse(r.stdout) as { diagnostics: { code: string; severity: string; message: string }[] };
  return diagnostics.filter((d) => d.severity !== "info" && (kernel || d.code !== "RW-W158")).map((d) => `rw check: ${d.code} ${d.message}`);
}

/** Makes the fixture at `dir` with the product, and has its parts built when `build`. */
export function makeFixture(rw: string, name: string, dir: string, build: boolean): void {
  const f = FIXTURES[name]!;
  const history = `${dir}-work`;
  cpSync(ROCKET_DIR, history, { recursive: true, filter: (p) => !/\/(\.rw|renders|runs|out)$/.test(p) });
  mkdirSync(join(history, "parts"));
  for (const [id, text] of Object.entries(f.parts)) writeFileSync(partFile(history, id), text());
  const about = `${f.about.split("\n").map((l) => `# ${l}\n`).join("")}`;
  const settings = join(history, "rocketwright.toml");
  writeFileSync(settings, about + readFileSync(settings, "utf8").replace(/^(#.*\n)+/, "") + (f.settings ?? ""));
  for (const p of f.placed) rwIn(rw, history, ["call", "part_place", JSON.stringify(p)]);
  if (build) rwIn(rw, history, ["part", "build"]);
  cpSync(history, dir, { recursive: true, filter: (p) => !/\/(\.rw|renders|runs|out)$/.test(p) });
  rmSync(history, { recursive: true, force: true });
}

const filesOf = (dir: string): string[] =>
  existsSync(dir)
    ? readdirSync(dir, { recursive: true, withFileTypes: true })
        .filter((e) => e.isFile())
        .map((e) => join(e.parentPath, e.name).slice(dir.length + 1))
        .filter((f) => !f.startsWith(".rw/"))
        .sort()
    : [];

// ---- the check ----------------------------------------------------------------------------

type Tables = Record<string, unknown> & { c: Record<string, Record<string, unknown>> };

function toml(file: string): Tables {
  const { parse } = createRequire(join(REPO_ROOT, "app/package.json"))("smol-toml") as { parse: (text: string) => Tables };
  return parse(readFileSync(file, "utf8"));
}

/**
 * A part lock, its rows by the kernel's source alone. The committed ones are from
 * before a pin had our own part in it (after a `+`, cad/identity.rs), and that part
 * moves with every patch: it is the numbers that have to be made again.
 */
const rowsOf = (file: string): Tables =>
  JSON.parse(JSON.stringify(toml(file)), (key, v: unknown) => (key === "pin" && typeof v === "string" ? sourceOf(v) : v)) as Tables;

/** `v` with its keys in order. */
const canonical = (v: unknown): string => JSON.stringify(v, (_, o: unknown) => (typeof o === "object" && o !== null && !Array.isArray(o) ? Object.fromEntries(Object.entries(o).sort(([a], [b]) => (a < b ? -1 : 1))) : o));

/** What of the committed text is not the rocket with these parts in these places. Needs no product. */
export function textProblems(name: string, dir = fixtureDir(name)): string[] {
  const f = FIXTURES[name]!;
  if (!existsSync(join(dir, "rocket.rw.toml"))) return [`${dir} is not there`];
  const bad: string[] = [];
  for (const [id, text] of Object.entries(f.parts)) {
    const file = partFile(dir, id);
    if (!existsSync(file) || readFileSync(file, "utf8") !== text()) bad.push(`${id}.part.toml is not what the generator writes`);
  }
  const [base, got] = [toml(join(ROCKET_DIR, "rocket.rw.toml")), toml(join(dir, "rocket.rw.toml"))];
  for (const { part, ...say } of f.placed) base.c[part] = { type: "part", document: part, ...say };
  for (const id of new Set([...Object.keys(base.c), ...Object.keys(got.c)])) {
    if (canonical(base.c[id]) !== canonical(got.c[id])) bad.push(`component ${id} is not as in the rocket the fixture is made of`);
  }
  if (canonical({ ...base, c: 0 }) !== canonical({ ...got, c: 0 })) bad.push("the rocket differs outside its components");
  for (const file of ["configs/i261.rw.toml", "sims/i261.rw.toml"]) if (readFileSync(join(dir, file), "utf8") !== readFileSync(join(ROCKET_DIR, file), "utf8")) bad.push(`${file} differs`);
  if (!existsSync(join(dir, LOCK))) bad.push("there is no part lock");
  return bad;
}

interface Evaluated {
  components: {
    id: string;
    parent: string;
    x_fore: number;
    x_aft: number;
    radial: number;
    roll: number;
    instances?: { roll: number; offset: number[] }[];
    shape: { status?: string; mount?: { status: string; pose?: { turn: number[][]; at: number[] } } };
  }[];
}

/** From a flat of the carrier to the axis, and from the carrier's fore end to its wire holes: the brief's, mm. */
const [FLAT, WIRE_HOLE] = [18.274572, 15];
/** Where the placed parts are, in mm from the fore end of the tube each is in, and how far from the axis. */
const PLACES: Record<string, { x: [number, number]; copies: number; out: number }> = {
  sled: { x: [65, 215], copies: 1, out: 0 },
  carrier: { x: [10, 290], copies: 1, out: 0 },
  light_strip: { x: [17.2, 282.8], copies: 4, out: FLAT },
};
const near = (a: number, b: number, by = 1e-3): boolean => Math.abs(a - b) <= by;

/** What of the evaluated rocket is not where the brief has it: each part along and off the axis, turned as drawn, the copies a quarter turn apart, and a wire hole under each strip. */
export function placeProblems(model: Evaluated, name: string): string[] {
  const bad: string[] = [];
  const of = (id: string) => model.components.find((c) => c.id === id);
  for (const { part } of FIXTURES[name]!.placed) {
    const [c, want] = [of(part), PLACES[part]!];
    const tube = c && of(c.parent);
    if (!c || !tube) {
      bad.push(`${part} is not in the rocket`);
      continue;
    }
    if (c.shape.status !== "current") bad.push(`${part} is ${String(c.shape.status)}`);
    const x = [c.x_fore, c.x_aft].map((v) => (v - tube.x_fore) * 1000);
    if (!x.every((v, i) => near(v, want.x[i]!))) bad.push(`${part} reaches from ${x.map((n) => n.toFixed(3)).join(" to ")} in ${c.parent}, not ${want.x.join(" to ")}`);
    const copies = c.instances ?? [];
    if (copies.length !== want.copies) bad.push(`${part} is there ${copies.length} times, not ${want.copies}`);
    if (!near(c.radial, 0) || copies.some((i, n) => !near(i.roll, (n * 2 * Math.PI) / want.copies) || i.offset.some((o) => !near(o, 0)))) bad.push(`the copies of ${part} are not turned evenly round the axis`);
    const { mount } = c.shape;
    if (mount && mount.status !== "current") bad.push(`the mount of ${part} is ${mount.status}`);
    const at = mount?.pose?.at.map((v) => v * 1000) ?? [c.x_fore * 1000, 0, 0];
    if (!near(at[0]!, c.x_fore * 1000) || !near(at[1]!, 0) || !near(at[2]!, want.out)) bad.push(`${part} sits at ${at.map((v) => v.toFixed(3)).join(", ")}, not ${want.out} from the axis`);
    if (mount?.pose?.turn.some((row, i) => row.some((v, j) => !near(v, i === j ? 1 : 0, 1e-6)))) bad.push(`${part} is turned on its mount`);
  }
  const [strip, carrierAt] = [of("light_strip"), of("carrier")];
  if (strip && carrierAt) {
    const hole = carrierAt.x_fore * 1000 + WIRE_HOLE;
    if (hole < strip.x_fore * 1000 || hole > strip.x_aft * 1000) bad.push("the strips are not over the wire holes");
  }
  return bad;
}

/** Where two records differ by more than the last digits of a number. */
export function differences(a: unknown, b: unknown, where = ""): string[] {
  if (typeof a === "number" && typeof b === "number") return near(a, b, 1e-6 * Math.max(Math.abs(a), Math.abs(b)) + 1e-12) ? [] : [`${where}: ${a}, now ${b}`];
  if (typeof a === "object" && typeof b === "object" && a && b) {
    const [x, y] = [a as Record<string, unknown>, b as Record<string, unknown>];
    return [...new Set([...Object.keys(x), ...Object.keys(y)])].flatMap((k) => differences(x[k], y[k], `${where}${where && "."}${k}`));
  }
  return a === b ? [] : [`${where}: ${JSON.stringify(a)}, now ${JSON.stringify(b)}`];
}

/** The rocket and its payload section as one STEP file each: every solid by its name and in its place, and a file in which two have changed names, or all are moved to the nose tip, is told from it. */
function assembled(rw: string, project: string, judge: boolean): string[] {
  const { components } = (JSON.parse(rwIn(rw, project, ["eval", "--json"])) as { model: { components: Placed[] } }).model;
  const written = (name: string, more: readonly string[]) => {
    const file = join(project, "out", name);
    const o = JSON.parse(rwIn(rw, project, ["export", "step", file, "--assembly", ...more, "--json"])) as { files: { component_ids: string[] }[] };
    return { file, text: readFileSync(file, "utf8"), ids: o.files[0]!.component_ids };
  };
  mkdirSync(join(project, "out"), { recursive: true });
  const whole = written("rocket.step", []);
  const bad = assemblyProblems(whole.text, components, whole.ids);
  const parts = components.filter((c) => c.shape.type === "part").map((c) => c.id);
  bad.push(...parts.filter((id) => !whole.ids.includes(id)).map((id) => `${id} is not in the STEP file of the rocket`));
  if (["carrier", "light_strip"].every((id) => parts.includes(id))) {
    const section = ["payload_tube", "carrier", "light_strip"];
    const { file, text } = written("payload.step", section.flatMap((id) => ["--component", id]));
    bad.push(...assemblyProblems(text, components, section));
    const fore = components.find((c) => c.id === "payload_tube")!.x_fore * 1000;
    const planted: [string, string][] = [
      ["the names of the tube and the carrier swapped", swapped(text, "payload_tube", "carrier")],
      ["the names of two strips swapped", swapped(text, "light_strip-1", "light_strip-2")],
      ["the section moved to the nose tip", shifted(text, -fore)],
    ];
    for (const [what, wrong] of planted) if (wrong === text || !assemblyProblems(wrong, components, section).length) bad.push(`nothing is found in a file with ${what}`);
    if (judge) {
      const r = spawnSync(join(REPO_ROOT, "tests/bar/cad/judge.sh"), ["--gold", "light-assembly", "--step", file], { encoding: "utf8" });
      if (r.status !== 0) bad.push(`the payload section: the judge: ${`${r.stdout}${r.stderr}`.trim() || String(r.error)}`);
    }
  }
  return bad;
}

/** The bar's judge on what the product exports of one part, in the forms the brief asks for. */
function judged(rw: string, project: string, id: string): string[] {
  const files = ["step", "stl", "3mf"].map((format) => {
    const file = join(project, "out", `${id}.${format}`);
    rwIn(rw, project, ["export", format, file, "--part", id]);
    return [format === "3mf" ? "--threemf" : `--${format}`, file];
  });
  const r = spawnSync(join(REPO_ROOT, "tests/bar/cad/judge.sh"), ["--gold", id.replaceAll("_", "-"), ...files.flat()], { encoding: "utf8" });
  return r.status === 0 ? [] : [`${id}: the judge: ${`${r.stdout}${r.stderr}`.trim() || String(r.error)}`];
}

/** Every problem, and a line for each thing looked at. */
export function check(rw: string | undefined, judge = false): { problems: string[]; said: string[] } {
  const problems: string[] = [];
  const said: string[] = [];
  for (const name of Object.keys(FIXTURES)) problems.push(...textProblems(name).map((p) => `${name}: ${p}`));
  if (!rw) {
    if (judge) problems.push("the judge needs a rocketwright to export with (--rw or RW_SIDECAR_BIN)");
    said.push("the committed text only: no rocketwright to read the projects with (--rw or RW_SIDECAR_BIN)");
    return { problems, said };
  }
  if (problems.length) return { problems, said };
  const tmp = mkdtempSync("/tmp/rw-nll-");
  try {
    const probe = join(tmp, "probe");
    cpSync(ROCKET_DIR, probe, { recursive: true, filter: (p) => !p.endsWith("/.rw") });
    const kernel = workerHere(rw, probe) === "kernel";
    if (judge && !kernel) problems.push("the judge needs a CAD worker with a kernel (RW_CAD_WORKER)");
    for (const [name, f] of Object.entries(FIXTURES)) {
      const bad = (more: string[]) => problems.push(...more.map((p) => `${name}: ${p}`));
      // The committed project, as the product reads it.
      const project = join(tmp, name);
      cpSync(fixtureDir(name), project, { recursive: true });
      rwIn(rw, project, ["fmt", "--check"]);
      const listed = JSON.parse(rwIn(rw, project, ["part", "list", "--json"])) as { parts: { id: string; state?: string; status?: string }[] };
      bad(Object.keys(f.parts).filter((id) => !listed.parts.some((p) => p.id === id && (p.state ?? p.status) === "current")).map((id) => `${id} is not current: ${JSON.stringify(listed.parts.find((p) => p.id === id))}`));
      bad(placeProblems((JSON.parse(rwIn(rw, project, ["eval", "--json"])) as { model: Evaluated }).model, name));
      bad(checkProblems(rw, project, kernel));
      said.push(`${name}: ${f.placed.map((p) => p.part).join(", ")} placed as in the brief`);

      // The same made again.
      const again = join(tmp, `${name}-again`);
      if (kernel) makeFixture(rw, name, again, true);
      if (kernel) {
        const [had, has] = [filesOf(project), filesOf(again)];
        bad([...new Set([...had, ...has])].filter((p) => p !== LOCK && (!had.includes(p) || !has.includes(p) || readFileSync(join(project, p), "utf8") !== readFileSync(join(again, p), "utf8"))).map((p) => `${p} is not what the script writes`));
        bad(differences(rowsOf(join(project, LOCK)), rowsOf(join(again, LOCK))).map((d) => `the lock: ${d}`));
        // After the comparisons: this writes its exports into the project.
        bad(assembled(rw, project, judge));
      }
      for (const id of Object.keys(f.parts)) {
        const want = LIT_EXPECTED[id]!;
        // An edit has the part built; what each feature came to is known after that.
        if (kernel) rwIn(rw, project, ["part", "edit", id, JSON.stringify([{ op: "describe_part", description: "Built by the check." }])]);
        const got = JSON.parse(rwIn(rw, project, ["part", "get", id, "--json"])) as PartGet;
        bad([...structureProblems(got, want), ...(kernel ? shapeProblems : numberProblems)(got, want)].map((p) => `${id}: ${p}`));
        if (kernel) bad(namelessProblems(rw, project, id).map((p) => `${id}: ${p}`));
        if (kernel && judge) bad(judged(rw, project, id));
        said.push(...report(got).map((l) => `${name}: ${id}: ${l}`));
        said.push(`${name}: ${id}: ${got.numbers?.volume_mm3 ?? "?"} mm^3${kernel ? `, built${judge ? " and judged" : ""}` : " in the lock; not built, no CAD worker with a kernel"}`);
      }
    }
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
  return { problems, said };
}

function main(argv: readonly string[]): number {
  const rw = argv.includes("--rw") ? argv[argv.indexOf("--rw") + 1] : process.env["RW_SIDECAR_BIN"];
  if (argv.includes("--check")) {
    const { problems, said } = check(rw && resolve(rw), argv.includes("--judge"));
    for (const s of said) console.log(`${s}`);
    for (const p of problems) console.error(`${p}`);
    console.log(problems.length ? `night-launch-lit: ${problems.length} problem(s)` : "night-launch-lit: ok");
    return problems.length ? 1 : 0;
  }
  if (!rw) throw new Error("--rw <rocketwright> or RW_SIDECAR_BIN");
  const tmp = mkdtempSync("/tmp/rw-nll-");
  try {
    const probe = join(tmp, "probe");
    cpSync(ROCKET_DIR, probe, { recursive: true, filter: (p) => !p.endsWith("/.rw") });
    if (workerHere(resolve(rw), probe) !== "kernel") throw new Error("the lock needs a CAD worker with a kernel: set RW_CAD_WORKER");
    for (const name of Object.keys(FIXTURES)) {
      makeFixture(resolve(rw), name, join(tmp, name), true);
      rmSync(fixtureDir(name), { recursive: true, force: true });
      cpSync(join(tmp, name), fixtureDir(name), { recursive: true });
      console.log(`wrote ${fixtureDir(name)}`);
    }
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
  return 0;
}

if (import.meta.main) process.exitCode = main(process.argv.slice(2));
