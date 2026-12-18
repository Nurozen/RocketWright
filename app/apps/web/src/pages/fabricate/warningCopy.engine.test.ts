/**
 * The warning copy (`warningCopy.ts`) against the engine's own words: every
 * case is a real dry run of `export_file` on a repository fixture (some
 * edited as the engine's tests edit them), so a change to a message in
 * `crates/rw-solid/src/diag.rs` shows up here instead of silently falling
 * back to the engine's wording.
 *
 * With `RW_SIDECAR_BIN` (as `make check-ts` sets it) the dry runs are taken
 * live and must equal `warningCopy.engine.json`, the same answers recorded
 * (both cut to what the copy reads; see `Answer`). Without it the recorded
 * answers stand in. To refresh the recording after
 * an engine change:
 *
 *     make bin-doubles
 *     cd app/apps/web && RW_BLESS=1 RW_SIDECAR_BIN=$PWD/../../../target/rw-doubles/rocketwright \
 *       pnpm exec vitest run src/pages/fabricate/warningCopy.engine.test.ts
 *
 * `RW-W305` (a STEP volume that differs from the mesh) is not here: no
 * fixture makes OpenCascade disagree with the mesh, so its case in
 * `warningCopy.test.ts` keeps the format of `step_volume`'s message.
 */
import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { schema } from "@rw/contracts";
import { describe, expect, it } from "vitest";
import { componentIndex, type ExportOut } from "./model.ts";
import { warningCopy, warningText, type WarningNames } from "./warningCopy.ts";

const REPO = fileURLToPath(new URL("../../../../../../", import.meta.url));
const RECORDED = fileURLToPath(new URL("./warningCopy.engine.json", import.meta.url));

/** `text` with `from` replaced once; `from` must be there, or the edit no longer means what it says. */
function replaced(text: string, from: string, to: string): string {
  if (!text.includes(from)) throw new Error(`the fixture no longer holds ${JSON.stringify(from)}`);
  return text.replace(from, to);
}

const VENTS_AT = 'attach = { to = "ring_fwd.fore", at = "fore", radial = "33 mm" }';

/** The kit's vents, 2 mm long and 2 mm into the 6 mm ring: three holes sealed inside it (`rw-project` `export_parts/evaluated.rs`). */
function sealedVents(text: string): string {
  const moved = replaced(text, VENTS_AT, 'attach = { to = "ring_fwd.fore", at = "fore", offset = "2 mm", radial = "33 mm" }');
  const at = moved.indexOf("[c.vents]");
  return moved.slice(0, at) + replaced(moved.slice(at), 'length = "6 mm"', 'length = "2 mm"');
}

/** The kit's vents replaced by one coaxial ring cut through the whole ring: the forward ring falls into two rings. */
function splitRing(text: string): string {
  const vents = text.slice(text.indexOf("[c.vents]"), text.indexOf("[c.boattail]"));
  return replaced(text, vents, '[c.vents]\ntype = "centering_ring"\nname = "Groove"\nattach = { to = "ring_fwd.fore", at = "fore" }\ncut = true\nlength = "6 mm"\nod = "70 mm"\nid = "60 mm"\n\n');
}

interface Case {
  project: string;
  edit?: (text: string) => string;
  request: schema.ExportFileIn;
}

const KIT = "fixtures/printable-kit";
const CASES: Record<string, Case> = {
  "thin-wall": { project: KIT, request: { format: "stl", components: ["body"], min_wall: "2.5 mm" } },
  "thin-wall-fins-and-plate": { project: KIT, request: { format: "stl", components: ["fins", "ring_fwd"], instances: "all", min_wall: "6.5 mm" } },
  "split-nose": { project: "fixtures/research-vehicle", request: { format: "stl", components: ["nose"] } },
  "too-big": { project: KIT, request: { format: "stl", components: ["body"], bed: ["200 mm", "200 mm", "200 mm"] } },
  "loose-merge": { project: KIT, request: { format: "stl", components: ["ring_fwd", "ring_aft"], merge: true } },
  "loose-merge-three": { project: KIT, request: { format: "stl", components: ["ring_fwd", "ring_aft", "nose"], merge: true } },
  "cut-split": { project: KIT, edit: splitRing, request: { format: "stl", components: ["ring_fwd"] } },
  "flat-outline": { project: KIT, request: { format: "dxf", components: ["fins_airfoil"] } },
  "sealed-cavity": { project: "fixtures/case1", request: { format: "stl", components: ["nose"] } },
  "sealed-by-cuts": { project: KIT, edit: sealedVents, request: { format: "stl", components: ["ring_fwd"] } },
  "bed-row": { project: KIT, request: { format: "3mf", components: ["body", "coupler", "bulkhead"] } },
};

/**
 * What a case's copy reads from the engine, and all the recording keeps:
 * the names of the components the copy can name (those in a solid, or quoted
 * in a warning), the solids, and each warning's code, message and hint (the
 * hint only on the fallback path, which the tests below refuse).
 */
interface Answer {
  components: { id: string; name: string }[];
  solids: { name: string; component_ids: string[]; instance?: number | null }[];
  diagnostics: Pick<schema.Diagnostic, "code" | "message" | "hint">[];
}

/** `components` cut to those `solids` hold or `diagnostics` quote, in the model's order. */
function namedOnly(components: Answer["components"], solids: Answer["solids"], diagnostics: Answer["diagnostics"]): Answer["components"] {
  const ids = new Set(solids.flatMap((s) => s.component_ids));
  for (const d of diagnostics) for (const m of `${d.message} ${d.hint ?? ""}`.matchAll(/`([^`]+)`/g)) ids.add(m[1]!);
  return components.filter((c) => ids.has(c.id));
}

function call<T>(bin: string, project: string, tool: string, args: object): T {
  const env: NodeJS.ProcessEnv = { ...process.env, RW_OFFLINE: "1" };
  delete env.ELECTRON_RUN_AS_NODE;
  delete env.RW_TEST_HOOKS;
  return JSON.parse(execFileSync(bin, ["--json", "call", "--project", project, tool, JSON.stringify(args)], { encoding: "utf8", env, stdio: ["ignore", "pipe", "pipe"] })) as T;
}

/** One case's dry run on a temp copy of its fixture (under /tmp: the sidecar's socket path must stay short). */
function live(bin: string, c: Case): Answer {
  const base = mkdtempSync("/tmp/rw-wcopy-");
  try {
    const project = join(base, "p");
    cpSync(join(REPO, c.project), project, { recursive: true });
    if (c.edit !== undefined) {
      const source = join(project, "rocket.rw.toml");
      writeFileSync(source, c.edit(readFileSync(source, "utf8")));
    }
    const out = call<schema.ExportOut>(bin, project, "export_file", { ...c.request, dry_run: true });
    const model = call<{ model: { components: { id: string; name: string }[] } }>(bin, project, "model_get", {});
    const solids = (out.solids ?? []).map(({ name, component_ids, instance }) => ({ name, component_ids, ...(instance == null ? {} : { instance }) }));
    const diagnostics = (out.diagnostics ?? []).filter((d) => /^RW-W3\d\d$/.test(d.code)).map(({ code, message, hint }) => ({ code, message, ...(hint === undefined ? {} : { hint }) }));
    return { components: namedOnly(model.model.components.map(({ id, name }) => ({ id, name })), solids, diagnostics), solids, diagnostics };
  } finally {
    rmSync(base, { recursive: true, force: true });
  }
}

const BIN = process.env.RW_SIDECAR_BIN;
const LIVE = BIN !== undefined && BIN !== "" && existsSync(BIN);
const recorded = (): Record<string, Answer> => (existsSync(RECORDED) ? (JSON.parse(readFileSync(RECORDED, "utf8")) as Record<string, Answer>) : {});

let answers: Record<string, Answer> | null = null;
function answersNow(): Record<string, Answer> {
  if (answers !== null) return answers;
  if (!LIVE) return (answers = recorded());
  const got = Object.fromEntries(Object.entries(CASES).map(([name, c]) => [name, live(BIN, c)]));
  if (process.env.RW_BLESS === "1") writeFileSync(RECORDED, `${JSON.stringify(got, null, 2)}\n`);
  return (answers = got);
}

/** The copy of each warning of a case, in the engine's order. */
function copies(name: string): { code: string; text: string; fallback: boolean; lead: string; detail: string | null; remedy: string | null }[] {
  const a = answersNow()[name];
  if (a === undefined) throw new Error(`${name}: not recorded; refresh warningCopy.engine.json (see this file's header)`);
  const out = { path: "", bytes: 0, sha256: "", solids: a.solids } as unknown as ExportOut;
  const names: WarningNames = { index: componentIndex(a.components as unknown as schema.EvalComponent[]), out };
  return a.diagnostics.map((d) => {
    const c = warningCopy(d as schema.Diagnostic, names);
    return { code: d.code, text: warningText(c), fallback: c.fallback, lead: c.lead, detail: c.detail, remedy: c.remedy };
  });
}

describe("the warning copy reads the engine's own words", () => {
  it.runIf(LIVE)("the recording is what the engine says now (refresh it as this file's header says)", { timeout: 180_000 }, () => {
    expect(answersNow()).toEqual(recorded());
  });

  it("covers every case, each with its warnings", { timeout: 180_000 }, () => {
    const all = answersNow();
    expect(Object.keys(all).sort()).toEqual(Object.keys(CASES).sort());
    for (const [name, a] of Object.entries(all)) expect(a.diagnostics.length, name).toBeGreaterThan(0);
  });

  it("no engine warning falls back to the engine's wording, and none shows a backtick or an id", { timeout: 180_000 }, () => {
    for (const name of Object.keys(CASES)) {
      for (const c of copies(name)) {
        expect(c.fallback, `${name} ${c.code}: ${c.text}`).toBe(false);
        expect(c.text, name).not.toMatch(/`|ring_fwd|ring_aft|fins_airfoil|-merged|-part\d/);
        expect(c.lead, name).toMatch(/^[A-Z].*\.$/);
      }
    }
  });

  it("RW-W300 thin wall", { timeout: 180_000 }, () => {
    expect(copies("thin-wall").map((c) => c.code)).toEqual(["RW-W300"]);
    const [body] = copies("thin-wall");
    expect(body!.lead).toBe("Body tube may be too thin to print.");
    expect(body!.detail).toMatch(/^Its .+ is 2 mm, under the 2\.5 mm minimum wall\.$/);
    expect(copies("thin-wall-fins-and-plate").map((c) => c.lead)).toEqual(["Fins may be too thin to print.", "Forward ring may be too thin to print."]);
  });

  it("RW-W302 a nose whose shell and shoulder do not join, and RW-W300 for its walls", { timeout: 180_000 }, () => {
    const all = copies("split-nose");
    expect(all.map((c) => c.code).sort()).toEqual(["RW-W300", "RW-W300", "RW-W302"]);
    const split = all.find((c) => c.code === "RW-W302")!;
    expect(split.lead).toBe("Nosecone comes out as 2 separate pieces.");
    expect(split.detail).toBe("Each piece is written as its own solid. Its shell and shoulder meet at x = 150 mm from the nose tip with no material joining them.");
  });

  it("RW-W302 a merge whose parts do not touch", { timeout: 180_000 }, () => {
    const two = copies("loose-merge").find((c) => c.code === "RW-W302")!;
    expect(two.text).toBe("Forward ring and Aft ring don't touch. The file will hold 2 separate pieces. 1 of them hangs above the bed: the pieces keep their places in the design. Turn off Merge to write one file each.");
    const three = copies("loose-merge-three").find((c) => c.code === "RW-W302")!;
    expect(three.lead).toBe("Forward ring, Aft ring and Nose cone don't all touch.");
    expect(three.detail).toBe("The file will hold 3 separate pieces. 2 of them hang above the bed: the pieces keep their places in the design.");
  });

  // One warning a case: its first copy, each part an exact string or a pattern.
  it.each<{ title: string; name: string; code: string; lead: string | RegExp; detail: string | RegExp; remedy?: string }>([
    { title: "RW-W301 too big", name: "too-big", code: "RW-W301", lead: "Body tube is larger than the print bed.", detail: /^It is [\d.]+ × [\d.]+ × [\d.]+ mm; the bed is 200 × 200 × 200 mm, so it is too long along [XYZ]( and [XYZ])*\.$/ },
    { title: "RW-W302 a part its own cuts split: one file of pieces, and the cut to change", name: "cut-split", code: "RW-W302", lead: "Forward ring comes out as 2 separate pieces.", detail: "Its cuts go right through it, so the file holds the pieces together.", remedy: "Move or shrink the cut in the model if it should stay in one piece." },
    { title: "RW-W303 a shaped fin drawn flat", name: "flat-outline", code: "RW-W303", lead: /^.+ airfoil section is not in the drawing\.$/, detail: "The DXF outline holds the fin's flat shape only." },
    { title: "RW-W306 a plate whose row of parts is longer than the bed", name: "bed-row", code: "RW-W306", lead: /^Side by side, the 3 parts in body\.3mf make a row [\d.]+ mm long, longer than the print bed\.$/, detail: "The file lays its parts in one row along X; the bed is 256 × 256 × 256 mm." },
  ])("$title", { timeout: 180_000 }, ({ name, code, lead, detail, remedy }) => {
    const expectText = (actual: string | null, want: string | RegExp) => (typeof want === "string" ? expect(actual).toBe(want) : expect(actual).toMatch(want));
    const [first] = copies(name);
    expect(first!.code).toBe(code);
    expectText(first!.lead, lead);
    expectText(first!.detail, detail);
    if (remedy !== undefined) expect(first!.remedy).toBe(remedy);
  });

  it("RW-W304 sealed cavities, from the producer and from cuts", { timeout: 180_000 }, () => {
    expect(copies("sealed-cavity").find((c) => c.code === "RW-W304")!.lead).toBe("Nose cone has a sealed cavity.");
    expect(copies("sealed-by-cuts").find((c) => c.code === "RW-W304")!.lead).toBe("Forward ring has 3 sealed cavities.");
  });
});
