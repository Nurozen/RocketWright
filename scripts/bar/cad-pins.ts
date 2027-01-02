/**
 * What the pinned kernel makes of every custom part under `fixtures/`, kept in
 * `tests/bar/cad/pins/<kernel version>.json`: what another version is held
 * against before the pin moves.
 *
 * For each part document (one entry for all copies of it) the file has the
 * numbers, how many bodies and faces there are, and every name something can be
 * referred to by; and the part locks of the fixture projects, which another
 * version finds in a project this one saved. Beside them it has the worker's
 * size, and under `timings` how long a rebuild takes: a length is changed a
 * little, each time to a value that was not built before, in a project that is
 * open, so the worker is running and warm. `rebuild_ms` is by the clock and for
 * people; `rebuild_cpu` is what the worker's process cost, which
 * cad-sync-gate.ts compares. `--check` looks at neither.
 *
 *   node scripts/bar/cad-pins.ts --rw <rocketwright>            writes the file; needs a worker with a kernel
 *   ... --check [--rw <rocketwright>]                           nothing written; exit 1 on a difference.
 *         Without a rocketwright (or RW_SIDECAR_BIN) or a kernel, only that
 *         the file has every part document as it is now.
 */
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { cpus, loadavg } from "node:os";
import { basename, join, relative, resolve } from "node:path";
import { REPO_ROOT } from "../../app/e2e/bar/paths.ts";
import { differences } from "../fixtures/night-launch-lit.ts";
import { makeProject, namesOf, sourceOf, workerHere, type Named } from "../fixtures/night-launch-parts.ts";

export const PINS = join(REPO_ROOT, "tests/bar/cad/pins");
/** One density for every part, so that a mass is a number of the part's alone: PETG, kg/m^3. */
const DENSITY = 1270;
const REBUILDS = 6;

interface Doc {
  id: string;
  /** Every copy of it, relative to the repository. */
  files: string[];
  sha256: string;
}

export interface Entry {
  files: string[];
  sha256: string;
  numbers: { bodies: number; faces: number; volume_mm3: number; area_mm2: number; mass_kg: number; center_mm: number[]; min_mm: number[]; max_mm: number[] };
  /** By kind, in order. */
  names: Record<string, string[]>;
  /** Labels of what shares its name with another. */
  shared_names: string[];
}

/** The least of several rebuilds: what else the machine does only ever adds. */
export interface Work {
  cpu_ms: number;
  /** Of the processor, where the system counts them; they hardly depend on the load. */
  instructions: number | null;
}

/** Where and how busy: a time from another processor says nothing, and one from a busy machine is too long. */
export interface Machine {
  platform: string;
  processor: string;
  cores: number;
  /** The load average over the last minute, at the end. */
  load: number;
  loaded: boolean;
}

export interface Evidence {
  about: string;
  /** The kernel's source, `<tag>@<commit>` ({@link sourceOf}). */
  kernel_pin: string;
  density_kg_m3: number;
  documents: Record<string, Entry>;
  /** The lines of each part lock under fixtures/. */
  locks: Record<string, string[]>;
  worker: { platform: string; bytes: number };
  timings: { machine: Machine; rebuilds: number; rebuild_ms: Record<string, { fastest: number; median: number }>; rebuild_cpu: Record<string, Work> };
}

export function machine(): Machine {
  const all = cpus();
  const load = Math.round(loadavg()[0]! * 10) / 10;
  return { platform: `${process.platform}-${process.arch}`, processor: all[0]?.model ?? "unknown", cores: all.length, load, loaded: load > all.length / 2 };
}

/** The part locks of the fixture projects, by file. */
export function locks(root = REPO_ROOT): Record<string, string[]> {
  const files = readdirSync(join(root, "fixtures"), { recursive: true, encoding: "utf8" }).filter((p) => p.endsWith("/parts/parts.lock.toml") && !p.includes(".rw/"));
  return Object.fromEntries(files.sort().map((f) => [`fixtures/${f}`, readFileSync(join(root, "fixtures", f), "utf8").split("\n")]));
}

/** The part documents under `root`'s fixtures. Two different ones of one id are told apart by their folder. */
export function documents(root = REPO_ROOT): Record<string, Doc> {
  const top = join(root, "fixtures");
  const byText = new Map<string, Doc>();
  for (const f of readdirSync(top, { recursive: true, encoding: "utf8" }).filter((p) => p.endsWith(".part.toml") && !p.includes(".rw/")).sort()) {
    const sha256 = createHash("sha256").update(readFileSync(join(top, f))).digest("hex");
    const file = `fixtures/${f}`;
    const had = byText.get(sha256);
    if (had) had.files.push(file);
    else byText.set(sha256, { id: basename(f, ".part.toml"), files: [file], sha256 });
  }
  const all = [...byText.values()];
  const key = (d: Doc) => (all.filter((o) => o.id === d.id).length === 1 ? d.id : `${d.id} (${d.files[0]!.split("/")[1]!})`);
  return Object.fromEntries(all.map((d): [string, Doc] => [key(d), d]).sort(([a], [b]) => (a < b ? -1 : 1)));
}

export function rwJson<T>(rw: string, args: readonly string[], fine: readonly number[] = [0]): T {
  const r = spawnSync(rw, args, { encoding: "utf8", maxBuffer: 1 << 28 });
  if (!fine.includes(r.status ?? -1)) throw new Error(`rw ${args.join(" ")}: ${r.stderr || r.stdout || String(r.error)}`);
  return JSON.parse(r.stdout) as T;
}

/** Names by kind and in order; those shared by several are listed by what they are called. */
export function sortedNames(all: readonly Named[]): Pick<Entry, "names" | "shared_names"> {
  const names: Record<string, string[]> = {};
  for (const kind of [...new Set(all.map((n) => n.kind))].sort()) names[kind] = all.filter((n) => n.kind === kind && n.exact).map((n) => n.name).sort();
  return { names, shared_names: all.filter((n) => !n.exact).map((n) => `${n.kind} ${n.label}`).sort() };
}

/** What the CAD worker that `parent` started has cost so far. */
function workSoFar(parent: number): Work {
  const ps = spawnSync("ps", ["-axo", "pid=,ppid=,comm="], { encoding: "utf8" });
  const mine = ps.stdout.split("\n").map((l) => /^\s*(\d+)\s+(\d+)\s+(.*)$/.exec(l)).filter((m) => m && Number(m[2]) === parent && m[3]!.includes("rw-cad-worker"));
  if (mine.length !== 1) throw new Error(`the open project has ${mine.length} CAD workers, not 1`);
  const r = spawnSync("python3", [join(REPO_ROOT, "scripts/bar/cpu_work.py"), mine[0]![1]!], { encoding: "utf8" });
  if (r.status !== 0) throw new Error(r.stderr || String(r.error));
  return JSON.parse(r.stdout) as Work;
}

/** The least of each. */
export const least = (all: readonly Work[]): Work => ({
  cpu_ms: Math.round(Math.min(...all.map((w) => w.cpu_ms))),
  instructions: all.some((w) => w.instructions === null) ? null : Math.min(...all.map((w) => w.instructions!)),
});

/** Each rebuild of a part in an open project, by the clock and by the worker's work. The first, which starts the worker, is left out. */
export async function rebuilds(rw: string, project: string, id: string, count = REBUILDS): Promise<(Work & { ms: number })[]> {
  const { params } = rwJson<{ params: { name: string; resolved: number; kind?: string }[] }>(rw, ["-C", project, "part", "get", id, "--json"]);
  const p = params.find((q) => q.kind === "length");
  if (!p) throw new Error(`${id} has no length to change, so its rebuild cannot be timed`);
  // The open project; every command below goes to it.
  const open = spawn(rw, ["-C", project, "mcp"], { stdio: ["pipe", "ignore", "ignore"] });
  const closed = new Promise((done) => open.once("exit", done));
  try {
    const socket = join(project, ".rw/sidecar.sock");
    for (let n = 0; !statSync(socket, { throwIfNoEntry: false }); n++) {
      if (n > 1200) throw new Error(`${id}: the project did not open`);
      await new Promise((r) => setTimeout(r, 50));
    }
    const took: (Work & { ms: number })[] = [];
    let before: Work = { cpu_ms: 0, instructions: 0 };
    for (let n = 0; n <= count; n++) {
      const value = `${(p.resolved + 0.1 * (n + 1)).toFixed(3)} mm`;
      const from = performance.now();
      rwJson(rw, ["-C", project, "part", "edit", id, JSON.stringify([{ op: "set_param", name: p.name, value }]), "--json"]);
      const ms = Math.round(performance.now() - from);
      const now = workSoFar(open.pid!);
      took.push({ ms, cpu_ms: now.cpu_ms - before.cpu_ms, instructions: now.instructions === null ? null : now.instructions - before.instructions! });
      before = now;
    }
    return took.slice(1);
  } finally {
    open.stdin.end();
    await closed;
  }
}

/** Builds every document and writes down what came out. */
export async function evidence(rw: string, timed = true): Promise<Evidence> {
  const doctor = rwJson<{ worker: string; expected_pin: string; handshake: { kernel_pin: string } }>(rw, ["cad", "doctor", "--json"]);
  if (doctor.handshake.kernel_pin !== doctor.expected_pin) throw new Error(`the worker has ${doctor.handshake.kernel_pin}, and the product expects ${doctor.expected_pin}`);
  const out: Evidence = {
    about: "Written by `make cad-pin-evidence`. What the kernel of this version makes of the custom parts under fixtures/. `timings` depends on the machine and its load.",
    kernel_pin: sourceOf(doctor.handshake.kernel_pin),
    density_kg_m3: DENSITY,
    documents: {},
    locks: locks(),
    worker: { platform: `${process.platform}-${process.arch}`, bytes: statSync(doctor.worker).size },
    timings: { machine: machine(), rebuilds: REBUILDS, rebuild_ms: {}, rebuild_cpu: {} },
  };
  const tmp = mkdtempSync("/tmp/rw-pins-");
  try {
    for (const [key, { id, files, sha256 }] of Object.entries(documents())) {
      const project = join(tmp, String(Object.keys(out.documents).length));
      makeProject(project, []);
      writeFileSync(join(project, "parts", `${id}.part.toml`), readFileSync(join(REPO_ROOT, files[0]!)));
      if (!Object.keys(out.documents).length && workerHere(rw, project) !== "kernel") throw new Error("the CAD worker here has no kernel");
      const m = rwJson<{ numbers: Omit<Entry["numbers"], "faces" | "mass_kg">; mass_kg: number }>(rw, ["-C", project, "part", "measure", id, "--density", String(DENSITY), "--json"]);
      const all = namesOf(rw, project, id);
      const { bodies, volume_mm3, area_mm2, center_mm, min_mm, max_mm } = m.numbers;
      out.documents[key] = {
        files,
        sha256,
        numbers: { bodies, faces: all.filter((n) => n.kind === "face").length, volume_mm3, area_mm2, mass_kg: m.mass_kg, center_mm, min_mm, max_mm },
        ...sortedNames(all),
      };
      if (!timed) continue;
      const all_took = await rebuilds(rw, project, id);
      const took = all_took.map((t) => t.ms).sort((a, b) => a - b);
      out.timings.rebuild_ms[key] = { fastest: took[0]!, median: took[took.length >> 1]! };
      out.timings.rebuild_cpu[key] = least(all_took);
    }
    out.timings.machine = machine();
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
  return out;
}

/** What another run has otherwise. Not looked at: the timings, and the worker's size, which our own code around the kernel changes too. */
export function evidenceProblems(had: Evidence, now: Evidence): string[] {
  const kept = ({ about: _a, timings: _t, worker: _w, ...rest }: Evidence) => rest;
  return differences(kept(had), kept(now));
}

/** The committed file has every part document as it is now, and no other; and every part lock. */
export function staleProblems(had: Evidence, now: Record<string, Doc>, locked?: Record<string, string[]>): string[] {
  const of = (d: Record<string, { files: string[]; sha256: string }>) => Object.fromEntries(Object.entries(d).map(([k, { files, sha256 }]) => [k, { files, sha256 }]));
  return [...differences(of(had.documents), of(now)), ...(locked ? differences(had.locks, locked, "locks") : [])];
}

/** The kernel this checkout is pinned to (`third_party/solidcraft/PIN`), and its file. */
export function pinned(): { pin: string; file: string } {
  const text = readFileSync(join(REPO_ROOT, "third_party/solidcraft/PIN"), "utf8");
  const [tag, commit] = ["tag", "commit"].map((k) => new RegExp(`^${k}=(\\S+)$`, "m").exec(text)?.[1]);
  if (!tag || !commit) throw new Error("third_party/solidcraft/PIN has no tag or no commit");
  return { pin: `${tag}@${commit}`, file: join(PINS, `${tag}.json`) };
}

async function main(argv: readonly string[]): Promise<number> {
  const said = argv.includes("--rw") ? argv[argv.indexOf("--rw") + 1] : process.env["RW_SIDECAR_BIN"];
  const rw = said && resolve(said);
  const { pin, file } = pinned();
  const name = relative(REPO_ROOT, file);
  if (!argv.includes("--check")) {
    if (!rw) throw new Error("--rw <rocketwright> or RW_SIDECAR_BIN");
    const made = await evidence(rw);
    if (made.kernel_pin !== pin) throw new Error(`built with ${made.kernel_pin}, and PIN has ${pin}`);
    mkdirSync(PINS, { recursive: true });
    writeFileSync(file, `${JSON.stringify(made, null, 1)}\n`);
    console.log(`wrote ${name}: ${Object.keys(made.documents).length} part documents`);
    return 0;
  }
  if (!existsSync(file)) throw new Error(`${name} is not there: run make cad-pin-evidence`);
  const had = JSON.parse(readFileSync(file, "utf8")) as Evidence;
  const problems = had.kernel_pin === pin ? staleProblems(had, documents(), locks()) : [`it is of ${had.kernel_pin}, and PIN has ${pin}`];
  const kernel = rw !== undefined && spawnSync(rw, ["cad", "doctor"], { stdio: "ignore" }).status === 0;
  if (kernel && !problems.length) {
    const now = await evidence(rw, false);
    problems.push(...evidenceProblems(had, now));
    console.log(`cad-pins: the worker has ${now.worker.bytes} bytes on ${now.worker.platform}; the file has ${had.worker.bytes} on ${had.worker.platform}`);
  }
  for (const p of problems) console.error(`cad-pins: ${p}`);
  console.log(problems.length ? `cad-pins: ${problems.length} problem(s) in ${name}; make cad-pin-evidence writes it anew` : `cad-pins: ok, ${kernel ? "every part built again" : "the part documents only: no rocketwright, or no CAD worker with a kernel"}`);
  return problems.length ? 1 : 0;
}

if (import.meta.main) process.exitCode = await main(process.argv.slice(2));
