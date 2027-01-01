/**
 * The rules of `make cad-sync-gate`, each with a fault planted. What needs the
 * kernel, the judge or cargo is tried by scripts/bar/cad-sync-gate-selftest.ts.
 */
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { least, pinned, type Evidence, type Machine } from "../../../scripts/bar/cad-pins.ts";
import { agreement, auditFound, brandFound, failedTests, featuresFound, goldGaps, judgedFound, previousTag, rebuildFound, rustFound, sizeFound, unraised, upgradeProblems } from "../../../scripts/bar/cad-sync-gate.ts";
import { REPO_ROOT } from "../bar/paths.ts";

const evidence = (): Evidence => JSON.parse(readFileSync(pinned().file, "utf8")) as Evidence;

const made: string[] = [];
afterEach(() => {
  for (const d of made.splice(0)) rmSync(d, { recursive: true, force: true });
});
/** A checkout with these files only. */
function checkout(files: Record<string, string>): string {
  const root = mkdtempSync(join(tmpdir(), "rw-sync-"));
  made.push(root);
  for (const [f, text] of Object.entries(files)) {
    mkdirSync(join(root, dirname(f)), { recursive: true });
    writeFileSync(join(root, f), text);
  }
  return root;
}

it("holds a pin against the newest evidence before it, and against its own when there is none", () => {
  const files = ["v0.77.0.json", "v0.100.0.json", "v0.9.0.json", "README.md"];
  expect(previousTag(files, "v0.78.0")).toBe("v0.77.0");
  expect(previousTag(files, "v0.101.0")).toBe("v0.100.0");
  expect(previousTag(files, "v0.77.0")).toBe("v0.9.0");
  expect(previousTag(["v0.77.0.json"], "v0.77.0")).toBe("v0.77.0");
  expect(() => previousTag(["v0.79.0.json"], "v0.78.0")).toThrow("no evidence");
});

it("lists what was done to our own code since its revision was raised", () => {
  const revision = (n: number) => `# the history\n${Array.from({ length: n }, (_, i) => `# ${i + 1}  what changed\n`).join("")}result_revision=${n}\n`;
  const root = checkout({ "cad/RESULT_REVISION": revision(1), "cad/crates/rw-cad/src/lib.rs": "// 1\n", "docs/a.md": "a\n" });
  expect(unraised(root)).toEqual([]); // no git
  const git = (...args: string[]) => expect(spawnSync("git", ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", ...args], { cwd: root }).status).toBe(0);
  const commit = (subject: string, files: Record<string, string>) => {
    for (const [f, text] of Object.entries(files)) writeFileSync(join(root, f), text);
    git("add", "-A");
    git("commit", "-q", "-m", subject);
  };
  git("init", "-q");
  commit("first", {});
  expect(unraised(root)).toEqual([]);
  commit("another volume", { "cad/crates/rw-cad/src/lib.rs": "// 2\n" });
  commit("a page", { "docs/a.md": "b\n" });
  commit("a word about the number", { "cad/RESULT_REVISION": `# more\n${revision(1)}` });
  expect(unraised(root).map((l) => l.replace(/^\S+ /, ""))).toEqual(["another volume"]);
  commit("raised with the change", { "cad/crates/rw-cad/src/lib.rs": "// 3\n", "cad/RESULT_REVISION": revision(2) });
  expect(unraised(root)).toEqual([]);
});

describe("agreement", () => {
  const with_ = (change: (e: Evidence) => void) => {
    const now = evidence();
    change(now);
    return agreement(evidence(), now).problems;
  };
  it("passes the same, and what is within the tolerance", () => {
    expect(with_(() => {})).toEqual([]);
    expect(
      with_((e) => {
        e.documents["sled"]!.numbers.volume_mm3 *= 1 + 9e-8;
        e.documents["sled"]!.numbers.center_mm[0]! += 9e-5;
      }),
    ).toEqual([]);
  });
  it.each<[string, (e: Evidence) => void, RegExp]>([
    ["a volume", (e) => (e.documents["sled"]!.numbers.volume_mm3 *= 1 + 1.2e-7), /^sled: volume/],
    ["a centre", (e) => (e.documents["led"]!.numbers.center_mm[2]! += 1.2e-4), /^led: centre/],
    ["a box", (e) => (e.documents["led"]!.numbers.max_mm[0]! += 1.2e-4), /^led: high corner/],
    ["the bodies", (e) => (e.documents["led"]!.numbers.bodies = 2), /^led: 2 bodies, were 1/],
    ["a name that is gone", (e) => e.documents["sled"]!.names["edge"]!.pop(), /^sled: 1 names are gone: edge /],
    ["a name that is new", (e) => e.documents["sled"]!.names["face"]!.push("f99:top"), /^sled: 1 names are new: face f99:top/],
    ["a name that several share now", (e) => e.documents["sled"]!.shared_names.push("face Wall"), /^sled: 1 names are new: shared by several: face Wall/],
    ["a volume that is no number", (e) => (e.documents["led"]!.numbers.volume_mm3 = NaN), /^led: volume/],
    ["another document", (e) => (e.documents["led"]!.sha256 = "0"), /^led: the part document is not the one/],
    ["a document that is gone", (e) => delete e.documents["led"], /^led: is no longer/],
  ])("sees %s", (_, change, why) => {
    const problems = with_(change);
    expect(problems).toHaveLength(1);
    expect(problems[0]).toMatch(why);
  });
});

it("flags a worker more than a tenth bigger, and one of another system", () => {
  const had = { platform: "darwin-arm64", bytes: 200e6 };
  expect(sizeFound(had, { ...had, bytes: 219e6 })).toEqual({ said: "219.0 MB, was 200.0 MB: +9.5 %", problems: [] });
  expect(sizeFound(had, { ...had, bytes: 221e6 }).problems).toEqual(["the worker is 10.5 % bigger, 10.0 % allowed"]);
  expect(sizeFound(had, { platform: "linux-x64", bytes: 200e6 }).problems).toHaveLength(1);
});

describe("the rebuild time", () => {
  const idle: Machine = { platform: "darwin-arm64", processor: "Apple M4", cores: 10, load: 1, loaded: false };
  const loaded: Machine = { ...idle, load: 30, loaded: true };
  const at = (machine: Machine, cpu_ms: number, instructions: number | null = 1e9) => ({ machine, work: { cpu_ms, instructions } });
  it("goes by processor time on an idle machine", () => {
    expect(rebuildFound(at(idle, 1000), at(idle, 1090)).problems).toEqual([]);
    expect(rebuildFound(at(idle, 1000), at(idle, 1110)).problems[0]).toMatch(/^a rebuild costs 11\.0 % more processor time/);
  });
  it("goes by instructions on a loaded one, both ways, and says so", () => {
    const slowed = rebuildFound(at(idle, 1000), at(loaded, 1400, 1.02e9));
    expect(slowed.problems).toEqual([]);
    expect(slowed.said).toContain("load 30 on 10 cores, a loaded machine");
    expect(slowed.said).toContain("the instructions decide");
    expect(rebuildFound(at(loaded, 1400), at(idle, 1000, 1.2e9)).problems[0]).toMatch(/^a rebuild takes 20\.0 % more instructions/);
  });
  it("still fails a longer time where nobody counts instructions", () => {
    expect(rebuildFound(at(idle, 1000, null), at(loaded, 1400, null)).problems[0]).toMatch(/loaded machine$/);
  });
  it("does not compare two processors", () => {
    expect(rebuildFound(at(idle, 1000), at({ ...idle, processor: "Apple M1" }, 1000)).problems).toHaveLength(1);
  });
  it("takes the least of the tries", () => {
    expect(least([{ cpu_ms: 3.4, instructions: 5 }, { cpu_ms: 2.2, instructions: 7 }])).toEqual({ cpu_ms: 2, instructions: 5 });
    expect(least([{ cpu_ms: 3, instructions: null }])).toEqual({ cpu_ms: 3, instructions: null });
  });
});

describe("the Rust version", () => {
  const files = (needs: string, cad: string, root: string, theirs?: string): Record<string, string> => ({
    "third_party/solidcraft/src/Cargo.toml": `[workspace.package]\nrust-version = "${needs}"\n`,
    "third_party/solidcraft/src/solidcore/Cargo.toml": '[workspace.package]\nrust-version = "1.85"\n',
    "cad/rust-toolchain.toml": `[toolchain]\nchannel = "${cad}"\n`,
    "rust-toolchain.toml": `[toolchain]\nchannel = "${root}"\n`,
    ...(theirs ? { "third_party/solidcraft/upstream/v1.0.0..v1.1.0/rust-toolchain.toml": `[toolchain]\nchannel = "${theirs}"\n` } : {}),
  });
  const problems = (...a: Parameters<typeof files>) => rustFound(checkout(files(...a)), "v1.1.0").problems;
  it("passes one that is new enough", () => {
    expect(problems("1.100", "1.100.1", "1.100.1")).toEqual([]);
    expect(problems("1.100", "1.101.0", "1.100.0", "1.101.0")).toEqual([]);
  });
  it("fails one that is not, in either workspace, and one that upstream does not build with", () => {
    expect(problems("1.101", "1.100.1", "1.101.0")).toEqual(["cad/rust-toolchain.toml has 1.100.1, and the kernel needs 1.101"]);
    expect(problems("1.101", "1.101.0", "1.100.1")).toEqual(["rust-toolchain.toml has 1.100.1, and the kernel needs 1.101"]);
    expect(problems("1.100", "1.100.1", "1.100.1", "1.102.0")).toHaveLength(1);
  });
});

describe("licences", () => {
  const list = "| Asset | Who | What | Licence |\n|---|---|---|---|\n| crates/v/src/icon.rs | x | mark | Brand (LICENSE-BRAND) |\n| crates/v/src/other.rs | x | y | MIT |\n";
  const src = "third_party/solidcraft/src/";
  it("fail a brand file among the sources, and a list that cannot be read", () => {
    expect(brandFound(checkout({ [`${src}ATTRIBUTION.md`]: list, [`${src}crates/v/src/other.rs`]: "" }))).toEqual({ said: "none of 1 brand files is built from", problems: [] });
    expect(brandFound(checkout({ [`${src}ATTRIBUTION.md`]: list, [`${src}crates/v/src/icon.rs`]: "" })).problems).toEqual([`${src}crates/v/src/icon.rs is under upstream's LICENSE-BRAND: drop it in PIN`]);
    expect(brandFound(checkout({ [`${src}ATTRIBUTION.md`]: "# Moved\n" })).problems).toHaveLength(1);
  });
  it("fail what the audit finds on them, and an audit that did not run", () => {
    expect(auditFound(0, "xtask audit: ok (all checks) on /x\n").problems).toEqual([]);
    const text = "audit: licence: cad/x: licence `GPL-3.0-only` can only be met under GPL\naudit: ork: a.ork: never commit one\n";
    expect(auditFound(1, text).problems).toEqual(["licence: cad/x: licence `GPL-3.0-only` can only be met under GPL"]);
    expect(auditFound(101, "error: could not compile `xtask`\n").problems).toHaveLength(1);
  });
});

describe("the feature list", () => {
  const table = readFileSync(join(REPO_ROOT, "docs/dev/cad-features.md"), "utf8");
  const named = [...table.matchAll(/`(\w+::\w*)`/g)].map((m) => m[1]!).filter((t) => t !== "solidcraft_doc::FeatureKind");
  const log = named.map((t) => `test ${t.endsWith("::") ? `${t}some` : t} ... ok`).join("\n");
  const kinds = ["sketch", "loft", "thread", "helix", "boolean", "split", "axis"];
  it("passes when every kind has a row and every test passed", () => {
    expect(named.length).toBeGreaterThan(25);
    expect(featuresFound(table, kinds, log).problems).toEqual([]);
  });
  it("fails a kind without a row, a test that failed and one that did not run", () => {
    expect(featuresFound(table.replace(/^\| `loft` .*\n/m, ""), kinds, log).problems).toEqual(["`loft` has no row in docs/dev/cad-features.md"]);
    expect(featuresFound(table, kinds, log.replace("kinds::fillet_and_chamfer ... ok", "kinds::fillet_and_chamfer ... FAILED")).problems[0]).toMatch(/^kinds::fillet_and_chamfer: FAILED/);
    expect(featuresFound(table, kinds, log.replace(/^.*outside::.*$/m, "")).problems[0]).toMatch(/^outside:: did not run/);
  });
});

it("fails a saved part that differs, cannot be built, was not looked at or is not told from this kernel's", () => {
  const of = (result: string, changes?: string[]) => ({ id: "sled", upgrade: { built_with: "v0.76.0@0", result, ...(changes ? { changes } : {}) } });
  expect(upgradeProblems("lit", [of("agrees")])).toEqual([]);
  expect(upgradeProblems("lit", [of("differs", ["volume 2 mm^3, was 1 mm^3"])])).toEqual(["lit: sled differs: volume 2 mm^3, was 1 mm^3"]);
  expect(upgradeProblems("lit", [of("cannot_build", ["no"]), of("waiting"), { id: "led" }])).toHaveLength(3);
});

it("names the tests a log of make check-fast says failed", () => {
  const log = "test a::b ... ok\ntest c::d ... FAILED\n FAIL  src/x.test.ts > takes long\napps/web test:  FAIL  src/y.test.ts > too\n FAIL  src/x.test.ts > takes long\n";
  expect(failedTests(log)).toEqual(["c::d", "src/x.test.ts > takes long", "src/y.test.ts > too"]);
});

describe("the gold parts", () => {
  it("are all built, and one nobody can build is a failure", () => {
    const metrics = JSON.parse(readFileSync(join(REPO_ROOT, "tests/bar/cad/gold/lit-rocket/metrics.json"), "utf8")) as { parts: object; variants: Record<string, unknown> };
    expect(goldGaps(metrics)).toEqual([]);
    expect(goldGaps({ ...metrics, variants: { ...metrics.variants, "sled-new": {} } })).toHaveLength(1);
  });
  it("fail on a check that failed or was skipped, and on a judge that did not run", () => {
    expect(judgedFound("led", 0, "PASS    step volume       82.26 mm3\nPASS    stl  bodies       1, gold 1\nled: PASSED\n")).toEqual({ said: "2", problems: [] });
    expect(judgedFound("led", 1, "PASS    step bodies       1\nFAIL    step volume       82.26 mm3, gold 83\n").problems).toEqual(["led: step volume       82.26 mm3, gold 83"]);
    expect(judgedFound("led", 0, "PASS    step bodies       1\nSKIPPED stl  slicer       no slicer\n").problems).toHaveLength(1);
    expect(judgedFound("led", 2, "uv: not found\n").problems).toEqual(["led: the judge could not run: uv: not found"]);
  });
});
