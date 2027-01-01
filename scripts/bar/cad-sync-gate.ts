/**
 * `make cad-sync-gate`: is the product whole at the kernel this checkout is
 * pinned to? For whoever moves the pin; docs/dev/cad-kernel-sync.md says what
 * to do about a line that fails.
 *
 * Ten lines, each with pass or fail and the number behind it. Every line is
 * tried even when one before it failed. What the kernel makes is held against
 * the evidence file of the version before (`tests/bar/cad/pins/`), or, where
 * there is none, against the pin's own: that is a rehearsal and is said so.
 * Nothing in the checkout is written, a gold file least of all.
 *
 *   node scripts/bar/cad-sync-gate.ts --rw <rocketwright>   (or RW_SIDECAR_BIN)
 *     --against <tag>     another evidence file than the version before
 *     --only <line>,...   some of the lines; the answer is then not the gate's
 *     --cad-log <file>    what `make cad-test` printed, in place of running it; not the gate's either
 *     --out <dir>         logs, exports and report.json; default a new folder under /tmp
 *
 * Exit 0: all pass. 1: a line fails. 2: it could not start.
 */
import { spawn, spawnSync } from "node:child_process";
import { cpSync, createWriteStream, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { REPO_ROOT } from "../../app/e2e/bar/paths.ts";
import { makeProject } from "../fixtures/night-launch-parts.ts";
import { goldCondition } from "./cad-brief.ts";
import { evidence, least, locks, machine, pinned, PINS, rebuilds, rwJson, type Evidence, type Machine, type Work } from "./cad-pins.ts";

// ---- what a line says --------------------------------------------------------------------------

export interface Found {
  /** The numbers behind the answer, on one line. */
  said: string;
  /** Empty for a pass. */
  problems: string[];
}
export interface Line extends Found {
  line: string;
  pass: boolean;
  seconds: number;
}

/** In the order they run: what takes seconds first, and the long ones last, so that the timing is not taken beside a build. */
export const LINES = {
  programs: "the programs are of this checkout",
  rust: "the Rust version the kernel needs",
  licence: "licences, and nothing of upstream's brand",
  size: "the worker's size",
  agreement: "the fixture parts, against the version before",
  upgrade: "saved projects open with their numbers",
  rebuild: "the rebuild time of the sled",
  gold: "the gold parts and variants, judged",
  workspace: "the checks of both workspaces",
  features: "a closed-form test for each kind of feature",
} as const;
export type LineId = keyof typeof LINES;

const more = (all: readonly string[], most = 5): string => `${all.slice(0, most).join(", ")}${all.length > most ? ` and ${all.length - most} more` : ""}`;
const by = (ratio: number): string => `${((ratio - 1) * 100).toFixed(1)} %`;
const percent = (ratio: number): string => `${ratio >= 1 ? "+" : ""}${by(ratio)}`;

// ---- which evidence ----------------------------------------------------------------------------

/** The numbers of a tag like v0.77.0, to put tags in order. */
const order = (tag: string): number => {
  const m = /^v(\d+)\.(\d+)\.(\d+)$/.exec(tag);
  if (!m) throw new Error(`${tag} is not a tag like v0.77.0`);
  return Number(m[1]) * 1e6 + Number(m[2]) * 1e3 + Number(m[3]);
};

/** The newest evidence file older than the pin; the pin's own when there is none. */
export function previousTag(files: readonly string[], tag: string): string {
  const tags = files.filter((f) => /^v[\d.]+\.json$/.test(f)).map((f) => f.slice(0, -".json".length));
  const older = tags.filter((t) => order(t) < order(tag)).sort((a, b) => order(b) - order(a));
  const found = older[0] ?? tags.find((t) => t === tag);
  if (!found) throw new Error(`tests/bar/cad/pins/ has no evidence of a version before ${tag}, nor of ${tag}: run make cad-pin-evidence at the old pin`);
  return found;
}

// ---- our own part of the name ---------------------------------------------------------------------

/** Where the number is that says what our own code makes of a part, and the code it is of. */
const REVISION = "cad/RESULT_REVISION";
const OURS = ["cad/crates/rw-cad/src", "cad/crates/rw-cad-worker/src"];

/** To whoever changed what a part comes out as: nothing else tells an installed RocketWright that what it kept is old. */
export const RAISE = `if it is our own code that makes another part of it and that is meant, raise result_revision in ${REVISION}, or projects go on with the old one`;

/**
 * The commits to our own code since somebody last raised the number, newest
 * first. No gate can say whether one of them changed a part that no test has,
 * so they are shown. Empty where git does not know: a copy, a shallow clone.
 */
export function unraised(root: string): string[] {
  const git = (...args: string[]) => spawnSync("git", args, { cwd: root, encoding: "utf8" }).stdout?.trim() ?? "";
  const raised = git("log", "-1", "--format=%H", "-G^result_revision=", "--", REVISION);
  return raised ? git("log", "--no-merges", "--format=%h %s", `${raised}..HEAD`, "--", ...OURS).split("\n").filter(Boolean) : [];
}

// ---- the lines, as far as they need no kernel ---------------------------------------------------

/** R12.4: the volume to 1e-7 of itself, the centre and the box to 1e-4 mm, the same bodies, the same names. */
export const AGREE = { volume: 1e-7, mm: 1e-4 };

/** `now` is what this kernel makes of the part documents as they are, `had` what the version before made. */
export function agreement(had: Pick<Evidence, "documents">, now: Pick<Evidence, "documents">): Found {
  const problems: string[] = [];
  let [volume, mm, names] = [0, 0, 0];
  for (const key of new Set([...Object.keys(had.documents), ...Object.keys(now.documents)])) {
    const [a, b] = [had.documents[key], now.documents[key]];
    if (!a || !b) {
      problems.push(`${key}: ${a ? "is no longer among the fixtures" : "is not in the evidence: it was made after it"}`);
      continue;
    }
    if (a.sha256 !== b.sha256) problems.push(`${key}: the part document is not the one the evidence is of, so the two say nothing about the kernel`);
    if (a.numbers.bodies !== b.numbers.bodies) problems.push(`${key}: ${b.numbers.bodies} bodies, were ${a.numbers.bodies}`);
    const off = Math.abs(b.numbers.volume_mm3 - a.numbers.volume_mm3) / Math.max(Math.abs(a.numbers.volume_mm3), Math.abs(b.numbers.volume_mm3));
    volume = Math.max(volume, off);
    if (!(off <= AGREE.volume)) problems.push(`${key}: volume ${b.numbers.volume_mm3} mm^3, was ${a.numbers.volume_mm3}: off by ${off.toExponential(1)} of it, ${AGREE.volume} allowed`);
    for (const [what, is] of [["center_mm", "centre"], ["min_mm", "low corner"], ["max_mm", "high corner"]] as const) {
      const off_mm = Math.max(...a.numbers[what].map((v, i) => Math.abs(v - b.numbers[what][i]!)));
      mm = Math.max(mm, off_mm);
      if (!(off_mm <= AGREE.mm)) problems.push(`${key}: ${is} [${b.numbers[what].join(", ")}] mm, was [${a.numbers[what].join(", ")}]: off by ${off_mm.toFixed(6)}, ${AGREE.mm} allowed`);
    }
    const all = (e: typeof a) => new Set([...Object.entries(e.names).flatMap(([kind, of]) => of.map((n) => `${kind} ${n}`)), ...e.shared_names.map((n) => `shared by several: ${n}`)]);
    const [x, y] = [all(a), all(b)];
    names += x.size;
    const [gone, come] = [[...x].filter((n) => !y.has(n)), [...y].filter((n) => !x.has(n))];
    if (gone.length) problems.push(`${key}: ${gone.length} names are gone: ${more(gone)}`);
    if (come.length) problems.push(`${key}: ${come.length} names are new: ${more(come)}`);
  }
  return { said: `${Object.keys(now.documents).length} parts, ${names} names; volumes within ${volume.toExponential(1)}, centres and boxes within ${mm.toFixed(6)} mm`, problems };
}

/** Bigger or slower than this is flagged. */
export const GROWTH = 1.1;

export function sizeFound(had: Evidence["worker"], now: Evidence["worker"]): Found {
  const mb = (n: number) => `${(n / 1e6).toFixed(1)} MB`;
  if (had.platform !== now.platform) return { said: `${mb(now.bytes)} on ${now.platform}`, problems: [`the evidence has the size on ${had.platform}: run the gate there`] };
  const ratio = now.bytes / had.bytes;
  const said = `${mb(now.bytes)}, was ${mb(had.bytes)}: ${percent(ratio)}`;
  return { said, problems: ratio > GROWTH ? [`the worker is ${by(ratio)} bigger, ${by(GROWTH)} allowed`] : [] };
}

const busy = (m: Machine): string => `load ${m.load} on ${m.cores} cores${m.loaded ? ", a loaded machine" : ""}`;

/**
 * By what the worker's process cost the processor, never by the clock. On a busy
 * machine even the processor time of the same worker is a third more, for the
 * slow cores and the lower clock it gets. So when either of the two was taken on
 * one, the instructions decide, which stay within a few percent, and the line
 * says so.
 */
export function rebuildFound(had: { machine: Machine; work: Work }, now: { machine: Machine; work: Work }): Found {
  const [a, b] = [had.machine, now.machine];
  const ratio = now.work.cpu_ms / had.work.cpu_ms;
  const counted = now.work.instructions !== null && had.work.instructions !== null ? now.work.instructions / had.work.instructions : undefined;
  const said = `${now.work.cpu_ms} ms of processor time, was ${had.work.cpu_ms}: ${percent(ratio)}${counted ? `; ${percent(counted)} instructions` : ""} (${busy(b)}; then ${busy(a)})`;
  if (a.platform !== b.platform || a.processor !== b.processor) return { said, problems: [`the evidence has the time on ${a.processor} (${a.platform}), and this is ${b.processor} (${b.platform}): run the gate there`] };
  const loaded = a.loaded || b.loaded;
  if (loaded && counted !== undefined) return { said: `${said}; the instructions decide`, problems: counted > GROWTH ? [`a rebuild takes ${by(counted)} more instructions, ${by(GROWTH)} allowed`] : [] };
  return { said, problems: ratio > GROWTH ? [`a rebuild costs ${by(ratio)} more processor time, ${by(GROWTH)} allowed${loaded ? "; one of the two was taken on a loaded machine" : ""}`] : [] };
}

const read = (root: string, file: string): string => readFileSync(join(root, file), "utf8");

/** The oldest Rust the kernel's manifests build on, and upstream's own where a commit range was fetched, against ours. */
export function rustFound(root: string, tag: string): Found {
  const at = (text: string, key: string, file: string): number[] => {
    const v = new RegExp(`^${key} *= *"(\\d+(?:\\.\\d+)*)"`, "m").exec(text)?.[1];
    if (!v) throw new Error(`${file} has no ${key}`);
    return v.split(".").map(Number);
  };
  const less = (a: number[], b: number[]) => [0, 1, 2].map((i) => (a[i] ?? 0) - (b[i] ?? 0)).find((d) => d !== 0)! < 0;
  const src = "third_party/solidcraft/src";
  const needs = [`${src}/Cargo.toml`, `${src}/solidcore/Cargo.toml`].map((f) => at(read(root, f), "rust-version", f)).reduce((a, b) => (less(a, b) ? b : a));
  const ours = ["cad/rust-toolchain.toml", "rust-toolchain.toml"].map((f) => [f, at(read(root, f), "channel", f)] as const);
  const problems = ours.filter(([, v]) => less(v, needs)).map(([f, v]) => `${f} has ${v.join(".")}, and the kernel needs ${needs.join(".")}`);
  // Only in what `scripts/cad/fetch.sh --range` wrote: the pinned source has no such file.
  const up = join(root, "third_party/solidcraft/upstream");
  const range = existsSync(up) && readdirSync(up).find((d) => d.endsWith(`..${tag}`) && existsSync(join(up, d, "rust-toolchain.toml")));
  let theirs = "";
  if (range) {
    const v = at(readFileSync(join(up, range, "rust-toolchain.toml"), "utf8"), "channel", range);
    theirs = `; upstream builds ${tag} with ${v.join(".")}`;
    if (less(v, ours[0]![1]) || less(ours[0]![1], v)) problems.push(`cad/rust-toolchain.toml has ${ours[0]![1].join(".")}, and upstream builds and tests ${tag} with ${v.join(".")}`);
  }
  return { said: `needs ${needs.join(".")}; ${ours.map(([f, v]) => `${f} ${v.join(".")}`).join(", ")}${theirs}`, problems };
}

/** The rows of upstream's list of assets that are under its brand licence; none of those files may be in what we build from. */
export function brandFound(root: string): Found {
  const src = join(root, "third_party/solidcraft/src");
  const files = readFileSync(join(src, "ATTRIBUTION.md"), "utf8")
    .split("\n")
    .filter((l) => l.startsWith("|") && l.includes("LICENSE-BRAND"))
    .map((l) => l.split("|")[1]!.trim());
  const problems = files.filter((f) => existsSync(join(src, f))).map((f) => `third_party/solidcraft/src/${f} is under upstream's LICENSE-BRAND: drop it in PIN`);
  // A list that names none is one this no longer reads.
  if (!files.length) problems.push("third_party/solidcraft/src/ATTRIBUTION.md names no file under LICENSE-BRAND: look at how upstream lists them now");
  return { said: `none of ${files.length} brand files is built from`, problems };
}

/** What `cargo xtask audit` said about licences. Its other findings are the workspace line's. */
const LICENCE_CHECKS = ["licence", "upstream", "banned", "notice"];
export function auditFound(status: number | null, text: string): Found {
  const found = [...text.matchAll(/^audit: ([\w-]+): (.+)$/gm)];
  const problems = found.filter(([, check]) => LICENCE_CHECKS.includes(check!)).map(([, check, what]) => `${check!}: ${what!}`);
  if (status !== 0 && !found.length) problems.push(`cargo xtask audit did not run: ${text.trim().split("\n").slice(-3).join(" ")}`);
  return { said: `cargo xtask audit has ${problems.length} findings on ${LICENCE_CHECKS.join(", ")}`, problems };
}

/** docs/dev/cad-features.md: every kind the product has is in a row, and every test a row names ran and passed. */
export function featuresFound(table: string, kinds: readonly string[], log: string): Found {
  const rows = table
    .split("\n")
    .filter((l) => l.startsWith("| `"))
    .map((l) => l.split("|").slice(1, -1))
    .map((c) => ({ about: c[0]!.trim(), ticked: [...c[0]!.matchAll(/`([^`]+)`/g)].map((m) => m[1]!), tests: [...c.at(-1)!.matchAll(/`([^`]+)`/g)].map((m) => m[1]!) }));
  const ran = new Map<string, string>();
  // One of two programs' tests may have the name of another's: a failure stays.
  for (const [, name, how] of log.matchAll(/^test (\S+) \.\.\. (\w+)/gm)) if ((ran.get(name!) ?? "ok") === "ok") ran.set(name!, how!);
  const problems: string[] = [];
  for (const k of kinds) if (!rows.some((r) => r.ticked.includes(k))) problems.push(`\`${k}\` has no row in docs/dev/cad-features.md`);
  const passed = new Set<string>();
  for (const { about, tests } of rows) {
    if (!tests.length) problems.push(`the row "${about}" names no test`);
    for (const t of tests) {
      // `sketch::` stands for all of that file.
      const of = [...ran].filter(([name]) => (t.endsWith("::") ? name.startsWith(t) : name === t));
      if (!of.length) problems.push(`${t} did not run ("${about}")`);
      for (const [name, how] of of) {
        if (how === "ok") passed.add(name);
        else problems.push(`${name}: ${how} ("${about}")`);
      }
    }
  }
  return { said: `${kinds.length} kinds in ${rows.length} rows; ${passed.size} tests passed`, problems };
}

/** The parts of a saved project as `rw part build` answers. */
export interface Listed {
  id: string;
  upgrade?: { built_with: string; result: string; changes?: string[] };
}
export function upgradeProblems(project: string, parts: readonly Listed[]): string[] {
  return parts.flatMap(({ id, upgrade }) => {
    if (!upgrade) return [`${project}: ${id} is not seen as another kernel's`];
    return upgrade.result === "agrees" ? [] : [`${project}: ${id} ${upgrade.result}: ${upgrade.changes?.join("; ") ?? "no reason given"}`];
  });
}

// ---- the gold parts -----------------------------------------------------------------------------

type Build = { doc: string; ops?: object[] } | { tube_mm: number };
/**
 * How each gold part is made from a part document we have (crates/rw-part/tests/data/), with
 * the change that makes the variant. The light assembly is the payload section of
 * fixtures/night-launch-lit, in one STEP file.
 */
export const GOLD: Record<string, Build> = {
  led: { doc: "led" },
  "light-strip": { doc: "light_strip" },
  "light-strip-n12": { doc: "light_strip", ops: [{ op: "set_param", name: "led_count", value: 12 }] },
  carrier: { doc: "carrier_tube" },
  "carrier-wirehole-20": { doc: "carrier_tube", ops: [{ op: "edit_sketch", feature: "Wire hole position", set: { "Wire hole from end": "20 mm" } }] },
  sled: { doc: "electronics_sled" },
  "sled-L170": { doc: "electronics_sled", ops: [{ op: "set_param", name: "sled_length", value: "170 mm" }] },
  "sled-walls-24": { doc: "electronics_sled", ops: [{ op: "set_param", name: "wall_height", value: "24 mm" }] },
  "sled-switch-10": { doc: "electronics_sled", ops: [{ op: "edit_sketch", feature: "Switch position", set: { "Switch hole from end": "10 mm" } }] },
  "sled-third-slot": { doc: "electronics_sled_third_slot" },
  "light-assembly": { tube_mm: 300 },
  "light-assembly-tube320": { tube_mm: 320 },
};

/** The gold parts and variants `metrics.json` has and `GOLD` cannot make, or the other way round. */
export function goldGaps(metrics: { parts: object; variants: object }): string[] {
  const want = [...Object.keys(metrics.parts), ...Object.keys(metrics.variants)];
  return [...want.filter((g) => !GOLD[g]).map((g) => `${g}: the gate does not know how to build it`), ...Object.keys(GOLD).filter((g) => !want.includes(g)).map((g) => `${g}: metrics.json has no such part`)];
}

/** One judged part: how many checks it passed, and those it did not. */
export function judgedFound(gold: string, status: number | null, text: string): Found {
  const { checks, verdict } = goldCondition(0, status, text);
  const bad = checks.filter((c) => c.verdict !== "pass").map((c) => `${gold}: ${c.verdict === "skipped" ? "SKIPPED " : ""}${c.check} ${c.text}`);
  if (verdict !== "pass" && !bad.length) bad.push(`${gold}: the judge could not run: ${text.trim().split("\n").slice(-3).join(" ")}`);
  return { said: String(checks.length - bad.length), problems: bad };
}

// ---- running things ------------------------------------------------------------------------------

/** Runs it with its output in `log`, and gives that back. */
function run(cmd: string, args: readonly string[], log: string, more: NodeJS.ProcessEnv = {}): Promise<{ status: number | null; text: string }> {
  mkdirSync(dirname(log), { recursive: true });
  // Of the gate's own: the test suites that `make check-fast` starts would take
  // it for the build with doubles they need.
  const { RW_SIDECAR_BIN: _, ...env } = process.env;
  return new Promise((done, fail) => {
    const to = createWriteStream(log);
    const p = spawn(cmd, args, { cwd: REPO_ROOT, env: { ...env, ...more }, stdio: ["ignore", "pipe", "pipe"] });
    p.stdout.pipe(to, { end: false });
    p.stderr.pipe(to, { end: false });
    p.once("error", fail);
    p.once("close", (status) => to.end(() => done({ status, text: readFileSync(log, "utf8") })));
  });
}

/** The tests of the app's packages and of our crates that a log says failed. */
export const failedTests = (text: string): string[] => [...new Set([...text.matchAll(/^.*?FAIL {2}(.+)$|^test (.+) \.\.\. FAILED$/gm)].map((m) => (m[1] ?? m[2])!.trim()))];

const tail = (text: string): string => text.trim().split("\n").slice(-6).join("\n    ");

export interface Asked {
  rw: string;
  out: string;
  against?: string;
  only?: LineId[];
  cadLog?: string;
}

export async function gate({ rw, out, against, only, cadLog }: Asked): Promise<{ ok: boolean; whole: boolean; lines: Line[] }> {
  const { pin } = pinned();
  const tag = pin.split("@")[0]!;
  const before = against ?? previousTag(readdirSync(PINS), tag);
  const had = JSON.parse(readFileSync(join(PINS, `${before}.json`), "utf8")) as Evidence;
  const rehearsal = had.kernel_pin === pin;
  const say = (text: string) => console.log(`cad-sync-gate: ${text}`);
  say(`${tag} against the evidence of ${before}${rehearsal ? ", its own: a rehearsal" : ""}; logs in ${out}`);

  const make = process.env["MAKE"] ?? "make";
  // RW_XTASK: the built program, for a copy of the checkout, which would compile it anew.
  const xtask = process.env["RW_XTASK"];
  const runXtask = (task: string, log: string) => run(xtask ?? process.env["CARGO"] ?? "cargo", xtask ? [task, "--root", REPO_ROOT] : ["xtask", task], join(out, log));
  const doctor = () => rwJson<{ worker: string; expected_pin: string; handshake?: { kernel_pin: string } }>(rw, ["cad", "doctor", "--json"]);
  const own = (name: string, id: string) => {
    const project = join(out, "projects", name);
    makeProject(project, []);
    return { project, file: join(project, "parts", `${id}.part.toml`) };
  };

  // Two lines read it, and it takes many minutes.
  let tested: Promise<{ status: number | null; text: string }> | undefined;
  const cadTest = () => (tested ??= cadLog ? Promise.resolve({ status: 0, text: readFileSync(cadLog, "utf8") }) : run(make, ["cad-test"], join(out, "cad-test.log")));

  const lines: Record<LineId, () => Found | Promise<Found>> = {
    programs: async () => {
      // Our patches and our own revision are in it as well (cad/identity.rs).
      const asked = await runXtask("cad-identity", "identity.log");
      const want = /^v\S+@\S+\+\S+$/m.exec(asked.text)?.[0];
      if (asked.status !== 0 || !want) throw new Error(`cargo xtask cad-identity did not run: ${tail(asked.text)}`);
      const d = doctor();
      const problems = [];
      if (d.expected_pin !== want) problems.push(`${rw} was built for ${d.expected_pin}, and this checkout is ${want}: build it again`);
      if (d.handshake?.kernel_pin !== want) problems.push(`${d.worker} is ${d.handshake?.kernel_pin ?? "(no answer)"}, and this checkout is ${want}: make cad-worker`);
      const since = unraised(REPO_ROOT);
      const open = since.length ? `; ${since.length} commits to our own code since result_revision was raised, none of which may change a part: ${more(since)}` : "";
      return { said: `${d.handshake?.kernel_pin ?? "no worker"}${open}`, problems };
    },
    rust: () => rustFound(REPO_ROOT, tag),
    licence: async () => {
      const r = await runXtask("audit", "audit.log");
      const [a, b] = [auditFound(r.status, r.text), brandFound(REPO_ROOT)];
      return { said: `${a.said}; ${b.said}`, problems: [...a.problems, ...b.problems] };
    },
    size: () => sizeFound(had.worker, { platform: machine().platform, bytes: statSync(doctor().worker).size }),
    agreement: async () => {
      const now = await evidence(rw, false);
      writeFileSync(join(out, "evidence.json"), `${JSON.stringify(now, null, 1)}\n`);
      return agreement(had, now);
    },
    upgrade: () => {
      const problems: string[] = [];
      let [rows, relabelled] = [0, 0];
      const saved = had.locks ?? {};
      if (!Object.keys(saved).length) problems.push(`the evidence of ${before} has no part locks: make it anew at that pin`);
      for (const file of Object.keys(locks())) if (!saved[file]) problems.push(`${file} is not in the evidence of ${before}`);
      for (const [file, text] of Object.entries(saved)) {
        const fixture = file.split("/")[1]!;
        const project = join(out, "projects", `saved-${fixture}`);
        cpSync(join(REPO_ROOT, "fixtures", fixture), project, { recursive: true, filter: (p) => !/\/(\.rw|renders|runs|out)$/.test(p) });
        // The rows as that version saved them. In a rehearsal they may be this
        // build's, which are not looked at again, so they get another's name.
        const this_build = `pin = "${doctor().expected_pin}"`;
        const other = "v0.0.0@0000000000000000000000000000000000000000";
        const lock = text.map((l) => {
          if (!l.startsWith("pin = ")) return l;
          rows++;
          if (l !== this_build) return l;
          relabelled++;
          return `pin = "${other}"`;
        });
        const at = join(project, "parts/parts.lock.toml");
        writeFileSync(at, lock.join("\n"));
        // What came of looking again is in the answer to this and is not kept.
        problems.push(...upgradeProblems(fixture, rwJson<{ parts: Listed[] }>(rw, ["-C", project, "part", "build", "--json"], [0, 1]).parts));
        if (readFileSync(at, "utf8") !== lock.join("\n")) problems.push(`${fixture}: the saved numbers were written over before anybody accepted others`);
      }
      const of = relabelled ? `, ${relabelled} of them this build's under another name` : "";
      return { said: `${rows} saved rows in ${Object.keys(saved).length} projects${of}`, problems };
    },
    rebuild: async () => {
      const key = "sled";
      const { project, file } = own("rebuild", key);
      writeFileSync(file, readFileSync(join(REPO_ROOT, had.documents[key]!.files[0]!)));
      const then = { machine: had.timings.machine, work: had.timings.rebuild_cpu?.[key] };
      if (!then.machine || !then.work) return { said: "nothing to compare with", problems: [`the evidence of ${before} has no processor time: make it anew at that pin`] };
      // The least of more tries, as long as it is too long: a busy machine only adds.
      let work: Work | undefined;
      let found: Found;
      let tries = 0;
      do {
        const took = await rebuilds(rw, project, key);
        work = least(work ? [work, ...took] : took);
        found = rebuildFound({ machine: then.machine, work: then.work }, { machine: machine(), work });
      } while (found.problems.length && ++tries < 3);
      return found;
    },
    gold: async () => {
      const bar = join(REPO_ROOT, "tests/bar/cad");
      const problems = goldGaps(JSON.parse(readFileSync(join(bar, "gold/lit-rocket/metrics.json"), "utf8")) as { parts: object; variants: object });
      let [good, checks] = [0, 0];
      for (const [gold, how] of Object.entries(GOLD)) {
        const files: string[] = [];
        let project: string;
        try {
          if ("tube_mm" in how) {
            project = join(out, "projects", gold);
            cpSync(join(REPO_ROOT, "fixtures/night-launch-lit"), project, { recursive: true, filter: (p) => !p.endsWith("/.rw") });
            const rocket = join(project, "rocket.rw.toml");
            const text = readFileSync(rocket, "utf8");
            const cut = text.replace(/(\[c\.payload_tube\][^[]*?\nlength = )"[^"]*"/, `$1"${how.tube_mm} mm"`);
            if (!cut.includes(`"${how.tube_mm} mm"`)) throw new Error("the fixture has no payload_tube with a length");
            writeFileSync(rocket, cut);
            const step = join(project, "out", `${gold}.step`);
            mkdirSync(dirname(step), { recursive: true });
            rwJson(rw, ["-C", project, "export", "step", step, "--assembly", ...["payload_tube", "carrier", "light_strip"].flatMap((c) => ["--component", c]), "--json"]);
            files.push("--step", step);
          } else {
            const made = own(gold, how.doc);
            project = made.project;
            writeFileSync(made.file, readFileSync(join(REPO_ROOT, "crates/rw-part/tests/data", `${how.doc}.part.toml`)));
            if (how.ops) rwJson(rw, ["-C", project, "part", "edit", how.doc, JSON.stringify(how.ops), "--json"]);
            mkdirSync(join(project, "out"), { recursive: true });
            for (const [format, flag] of [["step", "--step"], ["stl", "--stl"], ["3mf", "--threemf"]] as const) {
              const file = join(project, "out", `${gold}.${format}`);
              rwJson(rw, ["-C", project, "export", format, file, "--part", how.doc, "--json"]);
              files.push(flag, file);
            }
          }
        } catch (e) {
          problems.push(`${gold}: not built: ${(e as Error).message.slice(0, 400)}`);
          continue;
        }
        const r = await run(join(bar, "judge.sh"), ["--gold", gold, ...files], join(out, "judge", `${gold}.log`));
        const found = judgedFound(gold, r.status, r.text);
        checks += Number(found.said);
        problems.push(...found.problems);
        if (!found.problems.length) good++;
      }
      return { said: `${good} of ${Object.keys(GOLD).length} pass, ${checks} checks`, problems };
    },
    workspace: async () => {
      // One suite of the app at a time and two files of it. Some tests have a
      // time to keep, and on a busy machine a few miss it even so: there the
      // checks are tried up to three times, the last step alone when only that
      // one failed. A test that fails twice has failed, and one that failed
      // before it passed is told.
      const quiet = { PNPM_TEST_JOBS: "1", VITEST_MAX_WORKERS: "2" };
      let log = join(out, "check-fast.log");
      let last = await run(make, ["check-fast"], log, quiet);
      let rust = last.text;
      const failed = new Set<string>();
      for (let n = 2; n <= 3 && last.status !== 0 && machine().loaded; n++) {
        const now = failedTests(last.text);
        if (!now.length || now.some((t) => failed.has(t))) break;
        for (const t of now) failed.add(t);
        const step = /\[check-ts\] Error/.test(last.text) ? "check-ts" : "check-fast";
        log = join(out, `${step}-${n}.log`);
        last = await run(make, [step], log, quiet);
        if (step === "check-fast") rust = last.text;
      }
      const problems: string[] = [];
      const check = (what: string, r: { status: number | null; text: string }, at: string) => {
        if (r.status !== 0) problems.push(`${what} ended with ${r.status}, see ${at}:\n    ${[...failedTests(r.text).slice(0, 12), tail(r.text)].join("\n    ")}`);
      };
      check("make check-fast", last, log);
      const again = failed.size ? `; these failed before they passed: ${more([...failed])}` : "";
      const cad = await cadTest();
      check("make cad-test", cad, join(out, "cad-test.log"));
      // Without a worker named for them, `check-fast` leaves out the session's tests that need the kernel.
      const both = cadLog ? undefined : await run(make, ["cad-e2e"], join(out, "cad-e2e.log"));
      if (both) check("make cad-e2e", both, join(out, "cad-e2e.log"));
      const passed = (text: string) => [...text.matchAll(/^test result: \w+\. (\d+) passed/gm)].reduce((n, m) => n + Number(m[1]), 0);
      return {
        said: `make check-fast (${passed(rust)} Rust tests), make cad-test (${passed(cad.text)})${both ? ` and make cad-e2e (${passed(both.text)})` : ""}${again}`,
        problems,
      };
    },
    features: async () => {
      const { kinds } = rwJson<{ kinds: { name: string }[] }>(rw, ["part", "help", "--json"]);
      return featuresFound(read(REPO_ROOT, "docs/dev/cad-features.md"), kinds.map((k) => k.name), (await cadTest()).text);
    },
  };

  const done: Line[] = [];
  const began = Date.now();
  for (const id of Object.keys(LINES) as LineId[]) {
    if (only && !only.includes(id)) continue;
    const from = Date.now();
    let found: Found;
    try {
      found = await lines[id]();
    } catch (e) {
      found = { said: "could not be looked at", problems: [(e as Error).message] };
    }
    const line: Line = { line: id, pass: !found.problems.length, ...found, seconds: Math.round((Date.now() - from) / 1000) };
    done.push(line);
    say(`${line.pass ? "pass" : "FAIL"}  ${id.padEnd(10)} ${LINES[id]}: ${line.said} (${line.seconds} s)`);
    for (const p of line.problems) say(`        ${p}`);
    if (!line.pass && (id === "agreement" || id === "upgrade" || id === "gold")) say(`        ${RAISE}`);
  }
  const ok = done.every((l) => l.pass);
  const whole = !only && !cadLog;
  const minutes = Math.round((Date.now() - began) / 6000) / 10;
  writeFileSync(join(out, "report.json"), `${JSON.stringify({ pin, against: had.kernel_pin, rehearsal, whole, ok, minutes, machine: machine(), lines: done }, null, 1)}\n`);
  const failed = done.filter((l) => !l.pass).map((l) => l.line);
  if (!ok) say(`FAILED on ${failed.join(", ")} after ${minutes} minutes`);
  else if (whole) say(`PASSED: the product is whole at ${tag}${rehearsal ? " (a rehearsal: nothing older to hold it against)" : ""}, after ${minutes} minutes`);
  else say(`the lines asked for pass; this is not the whole gate (${done.length} of ${Object.keys(LINES).length} lines${cadLog ? ", the tests with the kernel not run" : ""})`);
  return { ok, whole, lines: done };
}

async function main(argv: readonly string[]): Promise<number> {
  const of = (flag: string) => (argv.includes(flag) ? argv[argv.indexOf(flag) + 1] : undefined);
  const rw = of("--rw") ?? process.env["RW_SIDECAR_BIN"];
  if (!rw) throw new Error("--rw <rocketwright> or RW_SIDECAR_BIN");
  const only = of("--only")?.split(",");
  const unknown = only?.find((l) => !(l in LINES));
  if (unknown !== undefined) throw new Error(`no line ${unknown}; there are ${Object.keys(LINES).join(", ")}`);
  const out = of("--out") ? resolve(of("--out")!) : mkdtempSync("/tmp/rw-cad-sync-gate.");
  if (existsSync(join(out, "report.json")) || existsSync(join(out, "projects"))) throw new Error(`${out} has another run in it`);
  mkdirSync(out, { recursive: true });
  const [against, cadLog] = [of("--against"), of("--cad-log")];
  const { ok } = await gate({ rw: resolve(rw), out, ...(against ? { against } : {}), ...(only ? { only: only as LineId[] } : {}), ...(cadLog ? { cadLog: resolve(cadLog) } : {}) });
  return ok ? 0 : 1;
}

if (import.meta.main) {
  process.exitCode = await main(process.argv.slice(2)).catch((e: unknown) => {
    console.error(`cad-sync-gate: ${(e as Error).message}`);
    return 2;
  });
}
