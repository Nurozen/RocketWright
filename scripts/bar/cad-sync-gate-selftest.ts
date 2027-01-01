/**
 * Shows that each line of `make cad-sync-gate` fails: one fault for each,
 * planted in a copy of this checkout under /tmp, where the copy's own gate then
 * runs that line with the real programs. The line must fail on that fault and
 * on nothing else, and the copy must have been changed by nothing but the
 * fault. Nothing here is touched.
 *
 *   node scripts/bar/cad-sync-gate-selftest.ts --rw <rocketwright>   (or RW_SIDECAR_BIN); needs a worker with a kernel
 *     --cad-log <file>    what `make cad-test` printed (`cad-test.log` of a gate's folder), for the lines workspace and features
 *     --only <line>,...
 *
 * The rules themselves have quick tests in app/e2e/__tests__/cad-sync-gate.test.ts.
 */
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { REPO_ROOT } from "../../app/e2e/bar/paths.ts";
import { pinned, PINS } from "./cad-pins.ts";
import { LINES, previousTag, type Line, type LineId } from "./cad-sync-gate.ts";

/** The evidence the gate compares with when nobody names another: the version's before. */
const PIN_FILE = `tests/bar/cad/pins/${previousTag(readdirSync(PINS), pinned().pin.split("@")[0]!)}.json`;

interface Fault {
  what: string;
  file: string;
  plant: (text: string) => string;
  /** Every problem the line may then report. */
  expect: RegExp;
}

/** The evidence, and the gold numbers, as far as a fault is planted in them. */
interface Numbers {
  worker: { bytes: number };
  documents: { sled: { numbers: { volume_mm3: number } } };
  timings: { rebuild_cpu: { sled: { cpu_ms: number; instructions: number } } };
  parts: { sled: { step: { volume_mm3: number } } };
}
const json = (change: (o: Numbers) => void) => (text: string): string => {
  const o = JSON.parse(text) as Numbers;
  change(o);
  return `${JSON.stringify(o, null, 1)}\n`;
};

const FAULTS: Record<LineId, Fault> = {
  programs: { what: "a PIN with another commit", file: "third_party/solidcraft/PIN", plant: (t) => t.replace(/^commit=.{8}/m, "commit=00000000"), expect: /and this checkout is v[\d.]+@00000000/ },
  rust: { what: "an older Rust", file: "cad/rust-toolchain.toml", plant: (t) => t.replace(/channel = "[^"]+"/, 'channel = "1.80.0"'), expect: /^cad\/rust-toolchain\.toml has 1\.80\.0/ },
  licence: { what: "upstream's mark among the sources", file: "third_party/solidcraft/src/crates/viewport/src/app_icon.rs", plant: () => "// the mark\n", expect: /app_icon\.rs is under upstream's LICENSE-BRAND/ },
  size: { what: "a worker a fifth smaller before", file: PIN_FILE, plant: json((e) => (e.worker.bytes = Math.round(e.worker.bytes / 1.2))), expect: /^the worker is 2\d\.\d % bigger/ },
  agreement: { what: "a sled two parts in ten million larger before", file: PIN_FILE, plant: json((e) => (e.documents.sled.numbers.volume_mm3 *= 1 + 2e-7)), expect: /^sled: volume/ },
  upgrade: { what: "a saved row with two parts in ten million more volume", file: PIN_FILE, plant: (t) => t.replace(/volume = 4\.873(\d+)e-5/, (_, d: string) => `volume = 4.873${String(Number(d) + 10 ** (d.length - 3)).padStart(d.length, "0")}e-5`), expect: /sled differs: .*volume/ },
  rebuild: {
    what: "a rebuild that cost less before",
    file: PIN_FILE,
    plant: json((e) => {
      e.timings.rebuild_cpu.sled.cpu_ms /= 1.5;
      e.timings.rebuild_cpu.sled.instructions /= 1.2;
    }),
    expect: /^a rebuild (costs|takes) \d/,
  },
  gold: { what: "the sled's gold volume 0.1 % larger (the bar's control, B5)", file: "tests/bar/cad/gold/lit-rocket/metrics.json", plant: json((m) => (m.parts.sled.step.volume_mm3 *= 1.001)), expect: /^sled: \w+ volume/ },
  workspace: { what: "a file that is not formatted", file: "crates/rw-part/src/lib.rs", plant: (t) => `${t}\npub fn   planted( ) {}\n`, expect: /^make check-fast ended with 2[\s\S]*planted\(\)/ },
  features: { what: "a kind without its row", file: "docs/dev/cad-features.md", plant: (t) => t.replace(/^\| `loft` .*\n/m, ""), expect: /^`loft` has no row/ },
};

/** The checkout without what it builds, with its own git index, so that what a run changes shows. */
function copy(to: string): void {
  const files = spawnSync("git", ["ls-files", "-z", "--cached", "--others", "--exclude-standard"], { cwd: REPO_ROOT, encoding: "utf8", maxBuffer: 1 << 28 }).stdout.split("\0").filter(Boolean);
  for (const f of files) {
    mkdirSync(join(to, dirname(f)), { recursive: true });
    copyFileSync(join(REPO_ROOT, f), join(to, f));
  }
  for (const p of ["app", ...["app/apps", "app/packages"].flatMap((d) => readdirSync(join(REPO_ROOT, d)).map((n) => `${d}/${n}`))]) {
    if (existsSync(join(REPO_ROOT, p, "node_modules"))) symlinkSync(join(REPO_ROOT, p, "node_modules"), join(to, p, "node_modules"));
  }
  // A clone, where the disk can: the source is large.
  const [from, src] = [join(REPO_ROOT, "third_party/solidcraft/src"), join(to, "third_party/solidcraft/src")];
  const r = spawnSync("cp", [...(process.platform === "darwin" ? ["-Rc"] : ["-R", "--reflink=auto"]), from, src], { encoding: "utf8" });
  if (r.status !== 0) throw new Error(`the kernel's source could not be copied: ${r.stderr}`);
  const git = (...args: string[]) => spawnSync("git", args, { cwd: to, encoding: "utf8" });
  git("init", "-q");
  if (git("add", "-A").status !== 0) throw new Error("the copy has no git index");
}

const changed = (root: string): string[] =>
  spawnSync("git", ["status", "--porcelain", "-uall"], { cwd: root, encoding: "utf8" })
    .stdout.split("\n")
    .filter((l) => l && l[1] !== " ")
    .map((l) => l.slice(3));

function main(argv: readonly string[]): number {
  const of = (flag: string) => (argv.includes(flag) ? argv[argv.indexOf(flag) + 1] : undefined);
  const rw = of("--rw") ?? process.env["RW_SIDECAR_BIN"];
  if (!rw) throw new Error("--rw <rocketwright> or RW_SIDECAR_BIN");
  const cadLog = of("--cad-log");
  const only = of("--only")?.split(",");
  const root = mkdtempSync("/tmp/rw-sync-selftest.");
  const checkout = join(root, "checkout");
  let wrong = 0;
  const built = spawnSync("cargo", ["build", "-q", "-p", "xtask"], { cwd: REPO_ROOT, encoding: "utf8" });
  if (built.status !== 0) throw new Error(`xtask does not build: ${built.stderr}`);
  const xtask = join(resolve(REPO_ROOT, process.env["CARGO_TARGET_DIR"] ?? "target"), "debug/xtask");
  try {
    copy(checkout);
    for (const [id, fault] of Object.entries(FAULTS) as [LineId, Fault][]) {
      if (only && !only.includes(id)) continue;
      // Without it the copy would compile the kernel.
      if ((id === "features" || id === "workspace") && !cadLog) {
        console.log(`selftest: SKIPPED ${id}: --cad-log names no log of make cad-test`);
        wrong++;
        continue;
      }
      const file = join(checkout, fault.file);
      const had = ((): string | undefined => {
        try {
          return readFileSync(file, "utf8");
        } catch {
          return undefined;
        }
      })();
      const planted = fault.plant(had ?? "");
      if (planted === had) throw new Error(`${id}: the fault changes nothing`);
      writeFileSync(file, planted);
      const out = join(root, id);
      const args = [join(checkout, "scripts/bar/cad-sync-gate.ts"), "--rw", resolve(rw), "--only", id, "--out", out, ...(cadLog ? ["--cad-log", resolve(cadLog)] : [])];
      // The audit as built here, or the copy would compile it, and here again each time.
      const r = spawnSync("node", args, { cwd: checkout, encoding: "utf8", maxBuffer: 1 << 28, env: { ...process.env, RW_XTASK: xtask } });
      const line = ((): Line | undefined => {
        try {
          return (JSON.parse(readFileSync(join(out, "report.json"), "utf8")) as { lines: Line[] }).lines[0];
        } catch {
          return undefined;
        }
      })();
      const others = line?.problems.filter((p) => !fault.expect.test(p)) ?? [];
      const written = changed(checkout).filter((f) => f !== fault.file);
      const why = [
        ...(r.status === 1 && line && !line.pass && line.problems.length ? [] : [`it ended with ${r.status}: ${`${r.stdout}${r.stderr}`.trim().slice(-600)}`]),
        ...others.map((p) => `it also reports: ${p}`),
        ...written.map((f) => `it wrote ${f}`),
        ...(readFileSync(file, "utf8") === planted ? [] : [`it wrote over ${fault.file}`]),
      ];
      wrong += why.length ? 1 : 0;
      console.log(`selftest: ${why.length ? "WRONG" : "ok   "} ${id.padEnd(10)} (${LINES[id]}) with ${fault.what}: ${line?.problems[0]?.split("\n")[0] ?? "no answer"}`);
      for (const w of why) console.log(`selftest:         ${w}`);
      if (had === undefined) rmSync(file);
      else writeFileSync(file, had);
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
  console.log(wrong ? `selftest: ${wrong} of the lines are not shown to fail` : "selftest: every line fails on its fault, and on nothing else");
  return wrong ? 1 : 0;
}

if (import.meta.main) process.exitCode = main(process.argv.slice(2));
