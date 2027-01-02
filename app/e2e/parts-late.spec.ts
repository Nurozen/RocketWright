/**
 * The kinds of feature that came last, over the real CAD worker: a thread by
 * its size in words, and a wall made on the curves of a sketch, picked in the
 * view. What their forms do is asserted whole in `features.page.test.tsx`.
 */
import { expect, test, type Page } from "@playwright/test";
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { sidecarBinary } from "./live.ts";
import { addPart, inSight, nightLaunch, openPart, real, workerHere, type NightLaunch } from "./parts-helpers.ts";

let night: NightLaunch;
test.beforeAll(async () => {
  if (!real) return;
  night = await nightLaunch();
  const sketch = (name: string, entities: unknown[], more = {}): unknown => ({ op: "add_feature", name, feature: { kind: "sketch", on: { plane: "xy" }, entities, ...more } });
  const point = (id: string, at: [number, number]): unknown => ({ id, type: "point", at });
  addPart(night.aux, "rod", [
    { op: "create_part", name: "Rod" },
    sketch("Section", [point("p1", [0, 0]), { id: "c1", type: "circle", center: "p1", radius: 4 }]),
    { op: "add_feature", name: "Shank", feature: { kind: "extrude", profiles: { sketch: "Section" }, distance: "30 mm" } },
    sketch("Rib path", [point("a", [10, 0]), point("b", [25, 0]), point("c", [30, 12]), point("d", [40, 14]), { id: "l1", type: "line", start: "a", end: "b" }, { id: "s1", type: "spline", through: ["b", "c", "d"] }]),
  ]);
});
test.afterAll(async () => night?.stop());

const SLOW = { timeout: 120_000 };
/** Kinds that share a button are in the menu beside it. */
const make = async (page: Page, beside: string, kind: string): Promise<void> => {
  await page.getByTestId(`parts.tool.${beside}.more`).click();
  await page.getByRole("menuitem", { name: kind, exact: true }).click();
  await expect(page.getByTestId("parts.dialog")).toBeVisible();
};

test("a thread takes its size in words and says what does not fit, and a wall is made on curves picked in the view", async ({ page }) => {
  test.setTimeout(300_000);
  test.skip(!real, "the stand-in makes up its shapes");
  test.skip(!(await openPart(page, night.aux, "rod")), "the part's view needs a renderer");
  const dialog = page.getByTestId("parts.dialog");
  const said = page.getByTestId("parts.dialog.said");

  const side = await inSight(page, "face", /^Shank · (?!top|bottom|start|end)/);
  await page.mouse.click(side.at.x, side.at.y);
  await make(page, "hole", "Thread");
  const size = page.locator('[data-field="size"] input');
  await size.fill("M6");
  await expect(dialog).toHaveAttribute("data-state", "failed", SLOW);
  await expect(said).toContainText(/M6 thread .+ 6(\.0+)? mm across/);
  await size.fill("M8");
  await expect(dialog).toHaveAttribute("data-state", "ready", SLOW);
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0, SLOW);
  await expect(page.getByTestId("parts.feature").last()).toHaveAttribute("data-status", "ok", SLOW);
  await expect(page.getByTestId("parts.feature.thread")).toHaveText("M8");

  await make(page, "shell", "Thicken");
  await expect(page.getByTestId("parts.sketch-picks")).toBeVisible(SLOW);
  // The line and the spline of the second sketch, by the ids the session gave them.
  for (const id of ["l", "b"]) {
    const curve = page.locator(`[data-testid="parts.sketch-pick"][data-ref*="/${id}"]`);
    await expect(curve).toHaveCount(1, SLOW);
    const at = async () =>
      curve.evaluate((g) => {
        const path = g.querySelector<SVGGeometryElement>("path, circle")!;
        const p = path.getPointAtLength(path.getTotalLength() * 0.4).matrixTransform(path.getScreenCTM()!);
        return { x: p.x, y: p.y };
      });
    // The view may be going to where the curves are.
    let was = await at();
    await expect.poll(async () => { const now = await at(); const still = Math.hypot(now.x - was.x, now.y - was.y) < 0.5; was = now; return still; }, { intervals: [200] }).toBe(true);
    await page.mouse.move(was.x, was.y, { steps: 3 });
    await page.mouse.click(was.x, was.y);
  }
  await expect(page.getByTestId("parts.dialog.ref")).toHaveText([/line 1/i, /spline 1/i]);
  await page.locator('[data-field="operation"]').locator("select").selectOption("new_body");
  await expect(dialog).toHaveAttribute("data-state", "ready", SLOW);
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0, SLOW);
  await expect(page.getByTestId("parts.feature").last()).toHaveAttribute("data-status", "ok", SLOW);
});

test("a STEP file of another program comes into the project and is joined to a part", async ({ page }) => {
  test.setTimeout(300_000);
  test.skip(!real, "the stand-in makes up its shapes");
  const out = spawnSync(sidecarBinary(), ["-C", night.aux.dir, "export", "step", join(night.aux.dir, "exports/old sled.step"), "--part", "sled", "--json"], { env: { ...process.env, RW_CAD_WORKER: workerHere() }, encoding: "utf8" });
  expect(out.status, out.stderr).toBe(0);
  test.skip(!(await openPart(page, night.aux, "rod")), "the part's view needs a renderer");
  await page.getByTestId("parts.bodies").click();
  await expect(page.getByTestId("part-bodies.none")).toBeVisible();
  await page.getByTestId("part-bodies.import").click();
  await page.getByRole("textbox", { name: "Path" }).fill(join(night.aux.dir, "exports/old sled.step"));
  await page.getByRole("button", { name: "Choose" }).click();
  await expect(page.getByTestId("part-bodies.said")).toHaveText(/^Old sled is in the project: 1 solid, [\d.]+ × [\d.]+ × [\d.]+ mm\.$/, SLOW);
  await expect(page.getByTestId("part-bodies.row")).toContainText("Not used yet");
  await page.getByTestId("part-bodies").getByRole("button", { name: "Close", exact: true }).click();

  await page.getByTestId("parts.tool.boolean").click();
  const by = (field: string) => page.getByRole("combobox", { name: `Add to ${field}` });
  await by("Target").selectOption({ index: 1 });
  await by("Tools").selectOption({ label: "Old sled (STEP)" });
  await expect(page.getByTestId("parts.dialog")).toHaveAttribute("data-state", "ready", SLOW);
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("parts.dialog")).toHaveCount(0, SLOW);
  await expect(page.getByTestId("parts.feature").last()).toHaveAttribute("data-status", "ok", SLOW);
  await page.getByTestId("parts.bodies").click();
  await expect(page.getByTestId("part-bodies.row")).toContainText("Used by Rod");
});
