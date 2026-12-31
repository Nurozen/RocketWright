/**
 * `node app/e2e/fixtures/step-pictures.ts` with RW_SIDECAR_BIN (or `make
 * bin-doubles`'s binary) and RW_CAD_WORKER naming a worker with a kernel: the
 * pictures the canned `part_edit` cards show
 * (`fixtures/threads/pictures/<page>.<step>.png`).
 *
 * Each is the picture the session itself answers the surface's own step with
 * (`tests/bar/surfaces.json`), so a card shows what the design history beside
 * it did. Run it, then `convert-threads.ts`, after a change to how a step is
 * drawn or to one of those steps.
 */
import { copyFileSync, cpSync, mkdirSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { writeEarlier } from "../bar/earlier.ts";
import { REPO_ROOT } from "../bar/paths.ts";
import { recordSeedSteps } from "../bar/seed-steps.ts";
import { loadSurfaces } from "../bar/surfaces.ts";
import { PICTURES_DIR } from "./convert-threads.ts";

const PAGES = ["s-parts-studio", "s-parts-agent"] as const;

const rw = process.env["RW_SIDECAR_BIN"] ?? join(REPO_ROOT, "target/rw-doubles/rocketwright");
mkdirSync(PICTURES_DIR, { recursive: true });
for (const page of PAGES) {
  const seed = loadSurfaces()[page]?.seed;
  if (seed === undefined) throw new Error(`${page} has no seed`);
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "rw-step-pictures-")));
  try {
    cpSync(join(REPO_ROOT, "fixtures", seed.fixture), dir, { recursive: true });
    writeEarlier(seed, dir);
    const { standIn } = await recordSeedSteps(seed, dir, rw, (step, out) => {
      const { step: ref, visual } = out as { step?: string; visual?: { path: string } };
      if (step.author !== "agent" || step.tool !== "part_edit") return;
      const n = /(\d+)$/.exec(ref ?? "")?.[1];
      if (n === undefined || visual === undefined) throw new Error(`${page}: "${step.label}" came back with no picture`);
      copyFileSync(join(dir, visual.path), join(PICTURES_DIR, `${page}.${n}.png`));
      console.log(`${page}.${n}.png: ${step.label}`);
    });
    if (standIn) throw new Error("the parts are the stand-in worker's: set RW_CAD_WORKER to one with a kernel");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
