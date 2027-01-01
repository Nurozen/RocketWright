/**
 * Pointing at a part in the browser: hovering colours the thing under the
 * pointer and names it, clicks and boxes pick, and Measure reads the picks
 * from the session (K10 to K13, K18, K24, R11.3). Every item is asserted whole
 * in `picking.page.test.tsx`; this is the same on a drawn picture, with a
 * worker behind it.
 */
import { expect, test, type Page } from "@playwright/test";
import { inSight, nightLaunch, openPart, real, things, type NightLaunch } from "./parts-helpers.ts";
import { frames } from "./viewport-helpers.ts";

let night: NightLaunch;
test.beforeAll(async () => void (night = await nightLaunch()));
test.afterAll(async () => night?.stop());

const tip = (page: Page) => page.getByTestId("parts.tip").locator(".rw-part-picking__words");

/** The colour of the picture at a point of the page. */
async function colourAt(page: Page, at: { x: number; y: number }): Promise<[number, number, number]> {
  await frames(page, 3);
  const png = (await page.screenshot({ clip: { x: Math.round(at.x) - 1, y: Math.round(at.y) - 1, width: 3, height: 3 } })).toString("base64");
  return page.evaluate(async (data) => {
    const bitmap = await createImageBitmap(await (await fetch(`data:image/png;base64,${data}`)).blob());
    const canvas = new OffscreenCanvas(3, 3);
    const ctx = canvas.getContext("2d")!;
    ctx.drawImage(bitmap, 0, 0);
    const [r, g, b] = ctx.getImageData(1, 1, 1, 1).data;
    return [r!, g!, b!] as [number, number, number];
  }, png);
}
const teal = ([r, g, b]: [number, number, number]): boolean => g - r > 30 && b - r > 20;

test("hover names and colours what is under the pointer, clicks and boxes pick it, and Measure reads it", async ({ page }) => {
  test.slow();
  test.skip(!(await openPart(page, night.aux, "sled")), "pointing at a part needs a renderer");
  const picking = page.getByTestId("parts.picking");

  // A face, an edge and a corner each light up under the pointer, with words and never a stored name.
  const face = await inSight(page, "face", real ? /^Battery walls · outer face$/ : /./);
  expect(teal(await colourAt(page, face.at))).toBe(false);
  await page.mouse.move(face.at.x, face.at.y);
  await expect(tip(page)).toHaveText(face.words);
  expect(teal(await colourAt(page, { x: face.at.x - 4, y: face.at.y - 4 })), "the hovered face is coloured").toBe(true);
  for (const kind of ["edge", "vertex"] as const) {
    const t = await inSight(page, kind);
    await page.mouse.move(t.at.x, t.at.y);
    await expect(tip(page)).toHaveText(t.words);
    await expect(picking).toHaveAttribute("data-hover", kind);
    // The row of the feature that made it is tinted; a ring there is what has the focus.
    const row = page.locator('.rw-feature-row[data-over="true"]:not([aria-selected="true"])');
    if ((await row.count()) > 0) expect(await row.evaluate((r) => [getComputedStyle(r).boxShadow, getComputedStyle(r).backgroundImage === "none"])).toEqual(["none", false]);
  }
  for (const kind of ["face", "edge", "vertex"] as const) for (const t of await things(page, kind)) expect(t.words).not.toMatch(/`|\bf\d+[:/]/);

  // R11.3: the highlight is there within 50 ms of the pointer stopping; the page's own time, for the browser's is the machine's.
  const took = await page.evaluate(async ({ x, y }) => {
    const canvas = document.querySelector('[data-testid="parts.view"] canvas')!;
    const send = (px: number, py: number) => canvas.dispatchEvent(new PointerEvent("pointermove", { clientX: px, clientY: py, bubbles: true }));
    const times: number[] = [];
    for (let i = 0; i < 9; i++) {
      send(5, 5);
      await new Promise((r) => requestAnimationFrame(() => r(null)));
      const from = performance.now();
      send(x, y);
      times.push(performance.now() - from);
    }
    return times.sort((a, b) => a - b)[4]!;
  }, face.at);
  test.info().annotations.push({ type: "hover", description: `${took.toFixed(1)} ms` });
  expect(took).toBeLessThan(50);

  // Click, click again, and more without a modifier.
  await page.mouse.click(face.at.x, face.at.y);
  await expect(picking).toHaveAttribute("data-picked", "1");
  const edge = await inSight(page, "edge");
  await page.mouse.click(edge.at.x, edge.at.y);
  await expect(picking).toHaveAttribute("data-picked", "2");
  await page.mouse.click(edge.at.x, edge.at.y);
  await expect(picking).toHaveAttribute("data-picked", "1");
  if (real) await expect(page.locator('[data-testid="parts.feature"][data-made="true"]')).toHaveText("Battery walls");
  // K18, the other way: a feature chosen in the list lights its faces, with nothing under the pointer.
  if (real) {
    await page.keyboard.press("Space");
    const spot = { x: face.at.x - 4, y: face.at.y - 4 };
    const walls = page.getByTestId("parts.feature").filter({ hasText: "Battery walls" });
    await walls.click();
    await page.mouse.move(5, 5);
    await expect.poll(async () => teal(await colourAt(page, spot)), { message: "the faces of the chosen feature are coloured" }).toBe(true);
    await page.getByTestId("parts.feature").filter({ hasText: "Standoffs" }).first().click();
    await page.mouse.move(5, 5);
    await expect.poll(async () => teal(await colourAt(page, spot)), { message: "and only its faces" }).toBe(false);
    await page.mouse.click(face.at.x, face.at.y);
    await expect(picking).toHaveAttribute("data-picked", "1");
  }
  // A drag turns the part and picks nothing.
  await page.mouse.move(face.at.x, face.at.y);
  await page.mouse.down();
  await page.mouse.move(face.at.x + 60, face.at.y + 10, { steps: 4 });
  await page.mouse.up();
  await expect(page.getByTestId("parts.view-cube")).not.toHaveAttribute("data-view", "iso");
  await expect(picking).toHaveAttribute("data-picked", "1");
  await page.keyboard.press("Space");
  await expect(picking).toHaveAttribute("data-picked", "0");
  await page.getByTestId("parts.views").click();
  await page.getByRole("menuitemcheckbox", { name: "Isometric" }).click();

  // The two boxes, about one corner: what is whole inside it, then what it touches.
  const corner = await inSight(page, "vertex");
  const box = page.getByTestId("parts.box");
  const drag = async (from: number, to: number): Promise<number> => {
    await page.keyboard.down("Shift");
    await page.mouse.move(corner.at.x + from, corner.at.y + from);
    await page.mouse.down();
    await page.mouse.move(corner.at.x + to, corner.at.y + to, { steps: 3 });
    await expect(box).toHaveAttribute("data-mode", to > from ? "inside" : "touch");
    await page.mouse.up();
    await page.keyboard.up("Shift");
    const n = Number(await picking.getAttribute("data-picked"));
    await page.keyboard.press("Space");
    return n;
  };
  const inside = await drag(-12, 12);
  expect(inside).toBeGreaterThan(0);
  expect(await drag(12, -12)).toBeGreaterThan(inside);

  // O steps through what lies behind.
  const again = await inSight(page, "face", real ? /^Battery walls · outer face$/ : /./);
  await page.mouse.move(again.at.x, again.at.y);
  await page.keyboard.press("o");
  await expect(page.getByTestId("parts.tip.depth")).toContainText("2 of ");
  await expect(tip(page)).not.toHaveText("");

  // Measure, by its key: the whole part, then what is picked.
  await page.keyboard.press("m");
  const measure = page.getByTestId("parts.measure");
  const row = (id: string) => measure.locator(`[data-reading="${id}"] dd`);
  await expect(measure).toHaveAttribute("data-state", "ready", { timeout: 60_000 });
  await expect(row("volume").first()).toHaveText(/^[\d.,]+ mm³$/);
  await page.getByTestId("parts.measure.material").selectOption({ index: 1 });
  await expect(row("mass")).toHaveText(/^[\d.]+ g$/, { timeout: 60_000 });
  await page.getByTestId("parts.filter").selectOption("body");
  const body = await inSight(page, "body");
  await page.mouse.click(body.at.x, body.at.y);
  await expect(row("center")).toHaveText(/ mm$/, { timeout: 60_000 });
  await page.keyboard.press("Space");
  await page.getByTestId("parts.filter").selectOption("any");
  // The stand-in's meshes and its measurements name faces differently.
  if (!real) return;

  await page.mouse.click(again.at.x, again.at.y);
  await expect(row("area")).toHaveText("1,330 mm²", { timeout: 60_000 });
  const top = await inSight(page, "edge", /^Extrude plate · edge between the (top and front|front and top) faces$/);
  await page.mouse.click(top.at.x, top.at.y);
  await expect(row("distance")).toHaveText(/^[\d.]+ mm$/, { timeout: 60_000 });
  await expect(row("angle")).toHaveText("0°");
  await page.keyboard.press("Space");
  await page.mouse.click(top.at.x, top.at.y);
  await expect(row("length")).toHaveText(/^1[45]\d(\.\d+)? mm$/, { timeout: 60_000 });
  await page.keyboard.press("Space");
  const round = await inSight(page, "face", /^Standoffs · round face/);
  await page.mouse.click(round.at.x, round.at.y);
  await expect(row("diameter")).toHaveText("6 mm", { timeout: 60_000 });
});
