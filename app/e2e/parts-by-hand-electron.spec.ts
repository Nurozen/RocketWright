/**
 * Bar B2 on the desktop with the real CAD worker: the sled of the brief built
 * by hand from a project with no custom part and no agent, exported from
 * Fabricate at 150 mm and at 170 mm, and the carrier's wire holes moved by
 * their one size (`parts-by-hand.ts` is the drive).
 *
 * RW_BY_HAND_OUT names a folder to keep the pictures, the exported files and
 * `tries.json` in, for the judge and for a reader:
 *   tests/bar/cad/judge.sh --gold sled --step sled-150.step --stl sled-150.stl
 * The spec itself compares each mesh with the gold part's size and volume, so
 * it needs nothing but the app.
 */
import { _electron as electron, expect, test } from "@playwright/test";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { REPO_ROOT } from "./bar/paths.ts";
import { DialogQueues } from "./electron-dialogs.ts";
import { lecturnEnv } from "./lecturn-env.ts";
import { SCRATCH, sidecarBinary } from "./live.ts";
import { killOrphans } from "./orphans.ts";
import { buildSled, exportOpenPart, Hand, moveWireHoles, setParameter } from "./parts-by-hand.ts";
import { real, workerHere } from "./parts-helpers.ts";

const DESKTOP = join(REPO_ROOT, "app/apps/desktop");
const gold = JSON.parse(readFileSync(join(REPO_ROOT, "tests/bar/cad/gold/lit-rocket/metrics.json"), "utf8")) as Record<"parts" | "variants", Record<string, { step: { size_mm: number[]; volume_mm3: number } }>>;

test.skip(!real, "RW_CAD_WORKER names no CAD worker, and the stand-in makes blocks");

interface Desk {
  hand: Hand;
  /** Where files and pictures go. */
  out: string;
  /** Says where the next save dialog puts its file. */
  saveTo(path: string): Promise<void>;
  close(): Promise<void>;
}

/** The desktop app on a copy of a fixture. */
async function desk(fixture: string, drive: string): Promise<Desk> {
  const base = mkdtempSync(join(SCRATCH, "rw-e2e-byhand-"));
  const project = join(base, "Night launch");
  cpSync(join(REPO_ROOT, "fixtures", fixture), project, { recursive: true });
  const out = process.env["RW_BY_HAND_OUT"] || join(base, "out");
  for (const d of [join(base, "docs"), out]) mkdirSync(d, { recursive: true });
  const env: Record<string, string> = {};
  for (const [k, v] of Object.entries(process.env)) if (v !== undefined) env[k] = v;
  delete env["ELECTRON_RUN_AS_NODE"];
  delete env["RW_TEST_HOOKS"];
  Object.assign(env, { RW_SIDECAR_BIN: sidecarBinary(), RW_CAD_WORKER: workerHere(), RW_OFFLINE: "1", RW_DOCUMENTS_DIR: join(base, "docs"), RW_USER_DATA_DIR: join(base, "user") });
  const lecturn = lecturnEnv(env, "rw-e2e-byhand-lecturn-", { fresh: true });
  const executablePath = createRequire(join(DESKTOP, "package.json"))("electron") as string;
  const app = await electron.launch({ executablePath, args: [join(DESKTOP, "src/main.ts"), "--project", project, "-ApplePersistenceIgnoreState", "YES"], env: { ...env, ...lecturn.env }, timeout: 120_000 });
  const page = await app.firstWindow({ timeout: 120_000 });
  const dialogs = new DialogQueues();
  await dialogs.install(app);
  await expect(page.locator('[role="treeitem"][data-part="nose"]')).toBeVisible({ timeout: 120_000 });
  const hand = new Hand(page, async (stage) => void (await page.screenshot({ path: join(out, `${drive}-${stage}.png`) })));
  return {
    hand,
    out,
    saveTo: (path) => dialogs.enqueue("showSaveDialog", { canceled: false, filePath: path }),
    async close() {
      writeFileSync(join(out, `${drive}-tries.json`), `${JSON.stringify(hand.done, null, 1)}\n`);
      await app.close();
      killOrphans([base, lecturn.dir ?? ""]);
      lecturn.cleanup();
      rmSync(base, { recursive: true, force: true });
    },
  };
}

/** The size and the volume inside a binary STL. */
function measured(path: string): { size: number[]; volume: number } {
  const bytes = readFileSync(path);
  const [low, high] = [[Infinity, Infinity, Infinity], [-Infinity, -Infinity, -Infinity]];
  let six = 0;
  for (let t = 0; t < bytes.readUInt32LE(80); t++) {
    const v = Array.from({ length: 9 }, (_, i) => bytes.readFloatLE(84 + 50 * t + 12 + 4 * i));
    for (const [i, x] of v.entries()) [low[i % 3], high[i % 3]] = [Math.min(low[i % 3]!, x), Math.max(high[i % 3]!, x)];
    const [ax, ay, az, bx, by, bz, cx, cy, cz] = v as [number, number, number, number, number, number, number, number, number];
    six += ax * (by * cz - bz * cy) - ay * (bx * cz - bz * cx) + az * (bx * cy - by * cx);
  }
  return { size: high.map((h, i) => h - low[i]!), volume: six / 6 };
}
function isGold(path: string, of: { step: { size_mm: number[]; volume_mm3: number } }): void {
  const { size, volume } = measured(path);
  for (const [i, want] of of.step.size_mm.entries()) expect(Math.abs(size[i]! - want), `${path}: its size along axis ${i} is ${size[i]}, not ${want}`).toBeLessThan(0.02);
  expect(Math.abs(volume / of.step.volume_mm3 - 1), `${path}: ${volume} mm3, not ${of.step.volume_mm3}`).toBeLessThan(0.002);
}

test("the sled of the brief, from an empty part to STEP and STL at two lengths, with no agent", async () => {
  test.setTimeout(900_000);
  const d = await desk("night-launch", "sled");
  try {
    await buildSled(d.hand);
    const save = (length: string) => (format: string) => d.saveTo(join(d.out, `sled-${length}.${format}`));
    await d.hand.stage("09-exported-150", () => exportOpenPart(d.hand, "Sled", ["step", "stl"], save("150"), "09-fabricate-150"));
    await d.hand.stage("10-length-170", () => setParameter(d.hand, "sled_length", "170"));
    await d.hand.stage("11-exported-170", () => exportOpenPart(d.hand, "Sled", ["step", "stl"], save("170"), "11-fabricate-170"));
    for (const [length, of] of [["150", gold.parts["sled"]!], ["170", gold.variants["sled-L170"]!]] as const) {
      isGold(join(d.out, `sled-${length}.stl`), of);
      expect(readFileSync(join(d.out, `sled-${length}.step`), "utf8").startsWith("ISO-10303-21;")).toBe(true);
    }
  } finally {
    await d.close();
  }
});

test("the carrier's wire holes moved from 15 to 20 by a double click on the size", async () => {
  test.setTimeout(600_000);
  const d = await desk("night-launch-lit", "carrier");
  try {
    await moveWireHoles(d.hand);
    await d.hand.stage("04-exported", () => exportOpenPart(d.hand, "Light carrier", ["step", "stl"], (format) => d.saveTo(join(d.out, `carrier-20.${format}`)), "04-fabricate"));
    isGold(join(d.out, "carrier-20.stl"), gold.variants["carrier-wirehole-20"]!);
  } finally {
    await d.close();
  }
});
