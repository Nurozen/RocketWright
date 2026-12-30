/**
 * Looking at a part and at the rocket (K25): the view cube sets the standard
 * views, and the section cuts the part, and the rocket, on a plane the user
 * can move. On the night-launch rocket with its two custom parts, built by the
 * CAD worker `RW_CAD_WORKER` names, else by the tests' stand-in, whose parts
 * are plain blocks: enough to look at from each side and to cut.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { makeProject } from "../../scripts/fixtures/night-launch-parts.ts";
import { auxProject, REPO, type AuxProject } from "./aux-project.ts";
import { SCRATCH } from "./live.ts";
import { frames, viewport, vp, WEB } from "./viewport-helpers.ts";

let src: string;
let aux: AuxProject;

test.beforeAll(async () => {
  const worker = process.env["RW_CAD_WORKER"] || join(dirname(process.env["RW_SIDECAR_BIN"] ?? join(REPO, "target/rw-doubles/rocketwright")), "rw-cad-worker-stand-in");
  if (!existsSync(worker)) throw new Error(`no CAD worker at ${worker}: run \`make bin-doubles\`, or set RW_CAD_WORKER`);
  src = join(mkdtempSync(join(SCRATCH, "rw-e2e-parts-")), "Night launch");
  makeProject(src);
  aux = await auxProject(src, "Night launch", { RW_CAD_WORKER: worker });
});
test.afterAll(async () => {
  await aux?.stop();
  if (src !== undefined) rmSync(dirname(src), { recursive: true, force: true });
});

/** Opens the project on Assembly with the Parts tab switched on. */
async function openProject(page: Page): Promise<void> {
  await page.goto(`${WEB}?rpc=${encodeURIComponent(aux.rpc)}&http=${encodeURIComponent(aux.http)}&page=01`);
  await expect(viewport(page)).toHaveAttribute("data-ready", "true", { timeout: 60_000 });
  await page.getByRole("button", { name: "Settings" }).first().click();
  await page.getByText("Show the Parts tab").click();
  await page.keyboard.press("Escape");
}

/** What is on screen at `what`: a number for the whole picture, and how many pixels are the green of a cut part's inside (nothing else in the view is green). */
async function look(page: Page, what: Locator): Promise<{ green: number; picture: number }> {
  const png = (await what.screenshot()).toString("base64");
  return page.evaluate(
    async (data) => {
      const bitmap = await createImageBitmap(await (await fetch(`data:image/png;base64,${data}`)).blob());
      const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
      const ctx = canvas.getContext("2d")!;
      ctx.drawImage(bitmap, 0, 0);
      const px = ctx.getImageData(0, 0, bitmap.width, bitmap.height).data;
      let green = 0;
      let picture = 0;
      for (let i = 0; i < px.length; i += 4) {
        if (px[i + 1]! - px[i]! > 18 && px[i + 2]! - px[i]! > 14) green++;
        picture = (Math.imul(picture, 31) + px[i]! + (px[i + 1]! << 8) + (px[i + 2]! << 16)) | 0;
      }
      return { green, picture };
    },
    png,
  );
}

test("the view cube sets standard views, and a section cuts the part or the rocket on a plane the user can move", async ({ page }) => {
  // Nine views and four cuts of two models, drawn in software where there is no GPU.
  test.slow();
  await openProject(page);
  test.skip((await vp<string>(page, "backend")) === "none", "looking at a part needs a renderer");

  // The part.
  await page.getByRole("tab", { name: "Parts", exact: true }).click();
  await page.locator('[data-testid="parts.tab"][data-part="sled"]').click();
  const view = page.getByTestId("parts.view");
  await expect(view).toHaveAttribute("data-part", "sled");
  await expect(view).toHaveAttribute("data-state", "ready", { timeout: 90_000 });
  const cube = page.getByTestId("parts.view-cube");
  const canvas = view.locator("canvas");
  await expect(cube).toHaveAttribute("data-view", "iso");
  const seen = [(await look(page, canvas)).picture];
  // The faces turned to the viewer in the isometric view, each from there.
  for (const side of ["top", "front", "right"]) {
    await page.getByTestId("parts.views").click();
    await page.getByRole("menuitemcheckbox", { name: "Isometric" }).click();
    await expect(cube).toHaveAttribute("data-view", "iso");
    await page.getByTestId(`parts.view-cube.${side}`).click();
    await expect(cube).toHaveAttribute("data-view", side);
    await frames(page, 3);
    seen.push((await look(page, canvas)).picture);
  }
  // Those it hides are in its menu.
  for (const [side, label] of [["back", "Back"], ["left", "Left"], ["bottom", "Bottom"], ["iso", "Isometric"]] as const) {
    await page.getByTestId("parts.views").click();
    await page.getByRole("menuitemcheckbox", { name: label }).click();
    await expect(cube).toHaveAttribute("data-view", side);
  }
  expect(new Set(seen).size, "each view shows another picture").toBe(seen.length);

  await frames(page, 3);
  const whole = await look(page, canvas);
  await page.getByTestId("parts.section").click();
  await expect(view).toHaveAttribute("data-section", "y");
  await frames(page, 3);
  const middle = await look(page, canvas);
  expect(middle.green, "the inside shows where the part is cut").toBeGreaterThan(whole.green + 200);
  const at = async () => Number(await view.getAttribute("data-section-at"));
  const centre = await at();
  const position = page.getByTestId("section-bar.position");
  await position.focus();
  for (let i = 0; i < 5; i++) await page.keyboard.press("PageUp");
  await expect.poll(at).toBeGreaterThan(centre);
  await frames(page, 3);
  expect((await look(page, canvas)).picture, "the cut moved with the plane").not.toBe(middle.picture);
  await page.getByTestId("section-bar.centre").click();
  await expect.poll(at).toBe(centre);
  await page.getByTestId("section-bar.axis-x").click();
  await expect(view).toHaveAttribute("data-section", "x");
  await page.getByTestId("parts.section").click();
  await expect(view).toHaveAttribute("data-section", "off");

  // The rocket.
  await page.getByRole("tab", { name: "Assembly", exact: true }).click();
  await expect(viewport(page)).toHaveAttribute("data-ready", "true");
  await page.getByTestId("toolbar.section").click();
  await expect(viewport(page)).toHaveAttribute("data-section", "true");
  await expect(viewport(page)).toHaveAttribute("data-section-at", "0.000");
  await frames(page, 3);
  const through = await vp<number>(page, "capPixels");
  expect(through, "cap pixels through the centre line").toBeGreaterThan(400);
  await position.focus();
  for (let i = 0; i < 4; i++) await page.keyboard.press("PageUp");
  await expect.poll(async () => Number(await viewport(page).getAttribute("data-section-at"))).toBeGreaterThan(0.2);
  await frames(page, 3);
  const nearer = await vp<number>(page, "capPixels");
  expect(nearer, "the rocket is still cut").toBeGreaterThan(0);
  expect(nearer, "and somewhere else").not.toBe(through);
  await page.getByTestId("section-bar.centre").click();
  await expect(viewport(page)).toHaveAttribute("data-section-at", "0.000");
  await frames(page, 3);
  expect(Math.abs((await vp<number>(page, "capPixels")) - through)).toBeLessThan(through * 0.02);
});
