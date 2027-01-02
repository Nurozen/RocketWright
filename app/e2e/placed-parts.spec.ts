/**
 * Custom parts in the rocket, on the live Assembly page (web bundle, app
 * server, night-launch project with two parts placed): each is drawn where the
 * model puts it, the section cuts and caps it, a click picks it, and one whose
 * shape is not on this computer is a box that says so. Runs with the real CAD
 * worker (`RW_CAD_WORKER`) and with the tests' stand-in, whose parts are
 * blocks: what is checked is where things are, from the model's own numbers.
 */
import { expect, test, type Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { rmSync } from "node:fs";
import { join } from "node:path";
import { nightLaunch, type NightLaunch } from "./parts-helpers.ts";
import { chip, frames, row, saveArtifact, viewport, vp, WEB } from "./viewport-helpers.ts";

/** Where the page gets a part's shape. */
const MESHES = /\/parts\/meshes\//;
let night: NightLaunch;

test.beforeAll(async () => {
  test.setTimeout(240_000);
  night = await nightLaunch([
    ["sled", "--to", "electronics_bay.mid", "--at", "mid", "--material", "petg"],
    ["carrier", "--to", "payload_tube.mid", "--at", "mid", "--offset", "-12 mm", "--spin", "30 deg", "--material", "petg"],
  ]);
});
test.afterAll(async () => night?.stop());

async function open(page: Page): Promise<void> {
  await page.goto(`${WEB}?rpc=${encodeURIComponent(night.aux.rpc)}&http=${encodeURIComponent(night.aux.http)}&page=01`);
  await expect(viewport(page)).toHaveAttribute("data-ready", "true", { timeout: 60_000 });
}

/** The app opens the project before its parts are built: until then they are listed as not drawn. */
const built = (page: Page) => expect(viewport(page)).not.toHaveAttribute("data-not-drawn", /./, { timeout: 90_000 });

interface Placed {
  id: string;
  x_fore: number;
  x_aft: number;
  shape: { solid: { min: number[]; max: number[] } };
}

/** What the engine makes of the project: where each part is and how big, in metres. */
function model(id: string): Placed {
  const out = JSON.parse(execFileSync(process.env["RW_SIDECAR_BIN"] ?? "rocketwright", ["-C", night.aux.dir, "--json", "eval"], { encoding: "utf8" })) as { model: { components: Placed[] } };
  return out.model.components.find((c) => c.id === id)!;
}

type Box = { min: [number, number, number]; max: [number, number, number] } | null;

test("a placed part is drawn where the model puts it, cut open by the section, and picked by a click", async ({ page }) => {
  test.slow();
  await open(page);
  await built(page);
  await expect(viewport(page)).not.toHaveAttribute("data-stand-ins", /./);
  const at = model("sled");
  const box = (await vp<Box>(page, "bodyBox", "sled"))!;
  const { min, max } = at.shape.solid;
  // To a tenth of a millimetre: a round face's mesh is that much inside it.
  for (const [got, want] of [[box.min, [at.x_fore, min[1]!, min[2]!]], [box.max, [at.x_aft, max[1]!, max[2]!]]] as const) for (const k of [0, 1, 2]) expect(Math.abs(got[k]! - want[k]!), `${k}`).toBeLessThan(1e-4);

  test.skip((await vp<string>(page, "backend")) === "none", "the cut and the click need a renderer");
  // Closed, nothing of it can be clicked; cut open, it can.
  expect(await vp(page, "pointFor", "carrier")).toBeNull();
  await page.getByTestId("toolbar.section").click();
  await expect(viewport(page)).toHaveAttribute("data-section", "true");
  await chip(page, "Side").click();
  await expect(viewport(page)).toHaveAttribute("data-view", "side");
  await frames(page, 3);
  // The carrier is turned in its tube, so the plane goes through the stand-in's block of it as well.
  const cut = (await vp<Record<string, { method: string[]; bodyVolume: number; volume: number; capArea: number }>>(page, "sectionStill"))["carrier"]!;
  expect(cut.method).toEqual(["manifold"]);
  expect(cut.volume).toBeLessThan(0.9 * cut.bodyVolume);
  expect(cut.capArea).toBeGreaterThan(0);
  saveArtifact("placed", "section-side.png", (await vp<{ png_base64: string }>(page, "capture")).png_base64);
  // Its cap is on the picture: hiding the part takes cap pixels away.
  const px = await vp<number>(page, "capPixels");
  await row(page, "carrier").getByTestId("tree.eye").click();
  await frames(page, 3);
  expect(await vp<number>(page, "capPixels")).toBeLessThan(px);
  await row(page, "carrier").getByTestId("tree.eye").click();
  await frames(page, 3);
  const p = (await vp<{ x: number; y: number } | null>(page, "pointFor", "carrier"))!;
  expect(p).not.toBeNull();
  await page.mouse.click(p.x, p.y);
  await expect(viewport(page)).toHaveAttribute("data-selected", "carrier");
});

test("a part that is built, and whose shape is not on this computer, is a box of its size that says so", async ({ page }) => {
  test.slow();
  await open(page);
  await built(page);
  // As after a clone: the lock file has the numbers, and the shapes are not kept in git.
  // The page has them made again; where that cannot be done, none comes.
  rmSync(join(night.aux.dir, ".rw/cache/parts"), { recursive: true, force: true });
  await page.route(MESHES, (r) => r.fulfill({ status: 404, headers: { "access-control-allow-origin": "*" } }));
  await page.reload();
  await expect(viewport(page)).toHaveAttribute("data-ready", "true", { timeout: 60_000 });
  await expect(viewport(page)).toHaveAttribute("data-stand-ins", "carrier,sled");
  await expect(page.getByTestId("vp.undrawn")).toContainText("is built, but its shape is not on this computer. The box is its size.");
  const at = model("sled");
  const box = (await vp<Box>(page, "bodyBox", "sled"))!;
  expect(box.min[0]).toBeCloseTo(at.x_fore, 6);
  expect(box.max[0]).toBeCloseTo(at.x_aft, 6);
  await page.getByTestId("toolbar.section").click();
  await frames(page, 3);
  saveArtifact("placed", "stand-ins.png", (await vp<{ png_base64: string }>(page, "capture")).png_base64);

  await page.unroute(MESHES);
  await page.reload();
  await expect(viewport(page)).toHaveAttribute("data-ready", "true", { timeout: 60_000 });
  await built(page);
  await expect(viewport(page)).not.toHaveAttribute("data-stand-ins", /./, { timeout: 60_000 });
});
