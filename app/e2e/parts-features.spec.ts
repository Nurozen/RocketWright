/**
 * Working on a part's features in the browser: the rollback bar, a feature's
 * dialog with its preview and its handle, the message of one that does not
 * build, a new place in the order, a name, and undo (K14 to K17, K19 to K21).
 * Every item is asserted whole in `features.page.test.tsx`; this is the same
 * with a session and a worker behind it. The stand-in rounds no edge, so what
 * hangs on real geometry runs only with `RW_CAD_WORKER`.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";
import { inSight, nightLaunch, openPart, real, shaped, type NightLaunch } from "./parts-helpers.ts";

let night: NightLaunch;
test.beforeAll(async () => void (night = await nightLaunch()));
test.afterAll(async () => night?.stop());

const SLOW = { timeout: 90_000 };
const row = (page: Page, name: string): Locator => page.getByTestId("parts.feature").filter({ has: page.getByText(name, { exact: true }) });
const names = (page: Page): Promise<string[]> => page.locator('[data-testid="parts.features.list"] > li').evaluateAll((all) => all.map((r) => r.querySelector(".rw-feature-row__name")?.textContent ?? "bar"));

/** Drags a row, or the bar, to just above another row's middle, or below it. */
async function drag(page: Page, what: Locator, to: Locator, side: "above" | "below"): Promise<void> {
  await what.scrollIntoViewIfNeeded();
  const a = (await what.boundingBox())!;
  const b = (await to.boundingBox())!;
  await page.mouse.move(a.x + 60, a.y + a.height / 2);
  await page.mouse.down();
  await page.mouse.move(a.x + 60, a.y + a.height / 2 - 8, { steps: 2 });
  await page.mouse.move(b.x + 60, side === "above" ? b.y + 3 : b.y + b.height - 3, { steps: 5 });
  await page.mouse.up();
}

test("features are rolled back, changed with a preview, moved and renamed, and only what is accepted is written", async ({ page }) => {
  test.slow();
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  const view = page.getByTestId("parts.view");
  const bar = page.getByTestId("parts.rollback");
  const dialog = page.getByTestId("parts.dialog");
  const undo = page.getByTestId("header.undo");
  const before = await names(page);
  const undoTo = await undo.getAttribute("data-target");
  expect(before.at(-1)).toBe("bar");

  // K16: the bar by the menu, by its arrows and by dragging. A view, so there is nothing to undo.
  await row(page, "Battery walls").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Roll to here" }).click();
  await expect(view).toHaveAttribute("data-showing", "rolled", SLOW);
  await expect(row(page, "Fillet edges")).toHaveAttribute("data-rolled", "true");
  await expect(row(page, "Battery walls")).not.toHaveAttribute("data-rolled", "true");
  await bar.click();
  await page.keyboard.press("ArrowUp");
  const walls = before.indexOf("Battery walls");
  await expect.poll(() => names(page)).toEqual([...before.slice(0, walls), "bar", ...before.slice(walls, -1)]);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await expect(row(page, "Strap slots")).not.toHaveAttribute("data-rolled", "true");
  await drag(page, bar, row(page, "Fillet edges"), "below");
  await expect.poll(() => names(page)).toEqual(before);
  await expect(view).not.toHaveAttribute("data-showing", "rolled", SLOW);
  expect(await undo.getAttribute("data-target")).toBe(undoTo);

  // K19, K21: a radius that does not build says so with the one that does; Escape leaves the part alone.
  await row(page, "Fillet edges").dblclick();
  const radius = dialog.getByRole("textbox", { name: "Radius" });
  await expect(radius).toHaveValue("1 mm");
  await expect(dialog).toHaveAttribute("data-state", "ready", SLOW);
  await expect(page.getByTestId("parts.view.preview")).toBeVisible();
  await radius.fill(real ? "1.5 mm" : "12 mm");
  await expect(dialog).toHaveAttribute("data-state", "failed", SLOW);
  const said = page.getByTestId("parts.dialog.said");
  await expect(said).toContainText(real ? /Too large: “Wall tops, inside” leaves 1 mm of the top face\. Use 0\.9\d* mm, which builds/ : /10 mm/);
  // The view shows the one that builds, and says which it is, on the tag too; the stand-in names none, and has no edge to put a tag at.
  await expect(page.getByTestId("parts.view")).toHaveAttribute("data-showing", real ? "would" : "before", SLOW);
  await expect(page.getByTestId("parts.view.preview")).toHaveText(real ? /Preview at 0\.9\d* mm · not applied/ : "Preview · not applied");
  if (real) await expect(page.getByTestId("parts.handle.tag")).toHaveText(/^R 0\.9\d* mm$/);
  await expect(page.getByTestId("parts.rollback")).toBeInViewport({ ratio: 0.9 });
  await expect(said).not.toContainText(/`|part_edit|\bf\d+[:/]/);
  if (real) {
    await page.getByTestId("parts.dialog.fix").click();
    await expect(dialog).toHaveAttribute("data-state", "ready", SLOW);
    await expect(radius).toHaveValue(/^0\.9\d* mm$/);
  }
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  expect(await undo.getAttribute("data-target")).toBe(undoTo);

  // By its handle, which goes down as the plate does, and accepted: one step, which undo takes back.
  await row(page, "Extrude plate").dblclick();
  const distance = dialog.getByRole("textbox", { name: "Distance", exact: true });
  await expect(distance).toHaveValue("3 mm");
  await expect(dialog).toHaveAttribute("data-state", "ready", SLOW);
  const handle = page.getByRole("slider", { name: "Distance handle" });
  const at = (await handle.boundingBox())!;
  await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2);
  await page.mouse.down();
  await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2 + 6, { steps: 3 });
  await page.mouse.up();
  await expect(distance).not.toHaveValue("3 mm");
  expect(Number.parseFloat(await distance.inputValue())).toBeGreaterThan(3);
  await expect(page.getByTestId("parts.handle.tag")).toHaveText(await distance.inputValue());
  await distance.fill("3.5 mm");
  await expect(dialog).toHaveAttribute("data-state", "ready", SLOW);
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0, SLOW);
  await shaped(page, "sled");
  await expect.poll(() => undo.getAttribute("data-target")).not.toBe(undoTo);
  await undo.click();
  await row(page, "Extrude plate").dblclick();
  await expect(distance).toHaveValue("3 mm", SLOW);
  await page.keyboard.press("Escape");
  await shaped(page, "sled");

  // K15: the name, in place.
  await row(page, "Pilot holes").click();
  await page.keyboard.press("F2");
  await page.getByTestId("parts.feature.name").fill("Insert holes");
  await page.keyboard.press("Enter");
  await expect(row(page, "Insert holes")).toHaveCount(1, SLOW);
  await expect(dialog).toHaveCount(0);

  // K17, K20: moved before the walls it rounds, the fillet stays in the list, marked, and the count filters to it.
  if (real) {
    await drag(page, row(page, "Wall tops, inside"), row(page, "Battery walls"), "above");
    const failed = page.getByTestId("parts.features.failed");
    await expect(failed).toBeVisible(SLOW);
    await expect(row(page, "Wall tops, inside")).toHaveAttribute("data-status", "failed");
    await expect(row(page, "Wall tops, inside")).toContainText(/\d+ edges? it was made on (is|are) no longer there/);
    await failed.click();
    for (const f of await page.getByTestId("parts.feature").all()) await expect(f).toHaveAttribute("data-status", "failed");
    await failed.click();
    await undo.click();
    await expect(failed).toHaveCount(0, SLOW);
    await shaped(page, "sled");

    // Shift+F takes the edge that is picked, and names it.
    await page.getByTestId("parts.views").click();
    await page.getByRole("menuitemcheckbox", { name: "Isometric" }).click();
    const edge = await inSight(page, "edge", /^Extrude plate · /);
    await page.mouse.click(edge.at.x, edge.at.y);
    await page.keyboard.press("Shift+F");
    await expect(page.getByTestId("parts.dialog.ref")).toHaveText(edge.words);
    await expect(dialog).toHaveAttribute("data-state", /ready|failed/, SLOW);
    await page.keyboard.press("Escape");
  }

  // Off, and on again.
  await row(page, "Fillet edges").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Suppress" }).click();
  await expect(row(page, "Fillet edges")).toHaveAttribute("data-status", "suppressed", SLOW);
  await undo.click();
  await expect(row(page, "Fillet edges")).toHaveAttribute("data-status", "ok", SLOW);
});

test("the list comes to rest at its end on a whole row, at every height it can have", async ({ page }) => {
  test.slow();
  await openPart(page, night.aux, "sled");
  const restless = await page.evaluate(async () => {
    const list = document.querySelector<HTMLElement>(".rw-parts-rail__list")!;
    const rail = document.querySelector<HTMLElement>(".rw-parts-rail")!;
    const tall = rail.getBoundingClientRect().height;
    const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
    const out: string[] = [];
    rail.style.flex = "none";
    // A row's height, a pixel at a time.
    for (let less = 1; less <= 37; less++) {
      rail.style.height = `${tall - less}px`;
      await wait(50);
      list.scrollTop = list.scrollHeight;
      await wait(100);
      const seen = new Set<string>();
      for (let i = 0; i < 5; i++) {
        await wait(17);
        const rows = [...list.querySelectorAll<HTMLElement>(".rw-feature-row")].map((r) => r.offsetTop - list.scrollTop);
        seen.add(String(rows.find((y) => y >= -2)));
      }
      if (seen.size > 1 || Number([...seen][0]) > 2) out.push(`${less} px less: the first whole row at ${[...seen].join(", ")}`);
    }
    return out;
  });
  expect(restless).toEqual([]);
});
