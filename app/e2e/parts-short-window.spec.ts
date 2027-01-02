/**
 * The Parts page in a window of 1280 x 800, over a real session: layout that a
 * unit test cannot see. The feature list shows as much as it has room for and
 * says how much is out of sight at each end, with the rollback bar in its own
 * place among the features; a feature's dialog has its last field in sight;
 * and the history and the part tabs, which have more than fits, close up to
 * their arrows, with no hole where what does not fit would be.
 */
import { expect, test, type Page } from "@playwright/test";
import { clickPart, inSight, openPart, real, seededProject, type NightLaunch } from "./parts-helpers.ts";

test.use({ viewport: { width: 1280, height: 800 } });

let night: NightLaunch;
// Six steps, four parts; the carrier has eleven features and the sled sixteen.
test.beforeAll(async () => void (night = await seededProject("s-parts-agent", true)));
test.afterAll(async () => night?.stop());

const SLOW = { timeout: 90_000 };

interface Listed {
  names: string[];
  seen: string[];
  above: number;
  below: number;
  /** Between the features it stands between, by where it is drawn. */
  barInPlace: boolean;
  barSeen: boolean;
}

/** The feature list as it is drawn. The bar comes with the part's features, so there is none for a moment after another part is opened. */
const listed = (page: Page): Promise<Listed> =>
  page.getByTestId("parts.features.list").evaluate((list) => {
    const box = list.getBoundingClientRect();
    const inside = (r: DOMRect) => r.top >= box.top - 3 && r.bottom <= box.bottom + 3;
    const rows = [...list.querySelectorAll<HTMLElement>('[data-testid="parts.feature"]')];
    const bar = list.querySelector<HTMLElement>('[data-testid="parts.rollback"]');
    const name = (r: HTMLElement) => r.querySelector(".rw-feature-row__name")!.textContent ?? "";
    const at = bar?.getBoundingClientRect();
    const [before, after] = [bar?.previousElementSibling?.getBoundingClientRect(), bar?.nextElementSibling?.getBoundingClientRect()];
    const count = (way: string) => Number(document.querySelector<HTMLElement>(`[data-testid="parts.features.${way}"]`)?.dataset["count"] ?? 0);
    return {
      names: rows.map(name),
      seen: rows.filter((r) => inside(r.getBoundingClientRect())).map(name),
      above: count("above"),
      below: count("below"),
      barInPlace: at !== undefined && (before === undefined || at.top >= before.bottom - 1) && (after === undefined || at.bottom <= after.top + 1),
      barSeen: at !== undefined && inside(at),
    };
  });

test("the feature list shows what it has room for, says what is out of sight, and has the rollback bar in its place", async ({ page }) => {
  test.slow();
  test.skip(!(await openPart(page, night.aux, "carrier")), "the part's view needs a renderer");
  await page.setViewportSize({ width: 1280, height: 800 });
  // Eleven features and the bar: all of them, so nothing is said to be missing.
  await expect.poll(() => listed(page)).toMatchObject({ above: 0, below: 0, barInPlace: true, barSeen: true });
  const all = await listed(page);
  expect(all.names).toHaveLength(11);
  expect(all.seen).toEqual(all.names);

  await clickPart(page, "sled");
  await expect(page.getByTestId("parts.view")).toHaveAttribute("data-part", "sled");
  await expect.poll(async () => (await listed(page)).names.length, SLOW).toBe(16);
  const more = (way: "above" | "below") => page.getByTestId(`parts.features.${way}`);
  for (const way of ["above", "below"] as const) {
    // It goes a page at a time, and the button is gone at the end, maybe while it is on its way under the pointer.
    await expect(async () => {
      if (await more(way).isVisible()) await more(way).click({ timeout: 2_000 });
      await expect(more(way)).toBeHidden({ timeout: 1_000 });
    }).toPass(SLOW);
    const now = await listed(page);
    // What is said to be out of sight is what is.
    expect(now.seen.length + now.above + now.below).toBe(16);
    expect(now.seen.length).toBeGreaterThanOrEqual(8);
    expect(now.barInPlace).toBe(true);
    // The bar is after the last feature, so it is in sight at that end and at no other.
    expect(now.barSeen).toBe(way === "below");
    expect(way === "above" ? now.seen[0] : now.seen.at(-1)).toBe(way === "above" ? now.names[0] : now.names.at(-1));
    await expect(more(way === "above" ? "below" : "above")).toBeVisible();
  }
  await more("above").click();
  await expect(page.getByTestId("parts.features.list")).toHaveAttribute("data-more", /after/);
});

test("the rows are as high in every window, and a tall one has the whole part", async ({ page }) => {
  test.slow();
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  const rows = page.getByTestId("parts.feature");
  for (const [width, height] of [[1536, 1024], [1440, 900], [1280, 800]] as const) {
    await page.setViewportSize({ width, height });
    await expect.poll(async () => (await rows.first().boundingBox())!.height).toBe(28);
    // It opens at the part's first feature.
    await expect.poll(() => listed(page)).toMatchObject({ above: 0, seen: expect.arrayContaining(["Sketch 1"]) });
  }
  await page.setViewportSize({ width: 1536, height: 1024 });
  await expect.poll(async () => (await listed(page)).seen.length).toBe(16);
  // What is said to be out of sight follows the rows by a frame: it is counted after they are laid out.
  await expect.poll(() => listed(page)).toMatchObject({ above: 0, below: 0, barSeen: true });
});

test("pointing at the model moves no row and fills none", async ({ page }) => {
  test.skip(!real, "the stand-in's faces are no feature's");
  test.slow();
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  const list = page.getByTestId("parts.features.list");
  const rows = page.getByTestId("parts.feature");
  await page.setViewportSize({ width: 1280, height: 800 });
  const plain = await rows.first().evaluate((r) => getComputedStyle(r).backgroundColor);
  await expect.poll(() => listed(page)).toMatchObject({ above: 0, seen: expect.not.arrayContaining(["Battery walls"]) });
  const wall = await inSight(page, "face", /^Battery walls · outer face/);
  await page.mouse.move(wall.at.x, wall.at.y);
  const over = page.locator('[data-testid="parts.feature"][data-over="true"]');
  await expect(over).toHaveText("Battery walls");
  expect(await over.evaluate((r) => getComputedStyle(r).backgroundColor)).toBe(plain);
  expect(await list.evaluate((l) => l.scrollTop)).toBe(0);
  // The way to it is marked instead.
  await expect(page.getByTestId("parts.features.below")).toHaveAttribute("data-over", "true");
});

test("with a sketch open the feature under the rollback bar is in sight, so the bar is not last under the shade", async ({ page }) => {
  test.slow();
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.getByTestId("parts.feature").filter({ has: page.getByText("Battery cradle", { exact: true }) }).dblclick();
  await expect(page.getByTestId("sketch")).toBeVisible(SLOW);
  await expect.poll(() => listed(page)).toMatchObject({ barInPlace: true, barSeen: true, seen: expect.arrayContaining(["Battery cradle", "Battery walls"]) });
});

test("a feature's dialog has its last field in sight, with the feature and the bar under it", async ({ page }) => {
  test.slow();
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.getByTestId("parts.feature").filter({ has: page.getByText("Fillet edges", { exact: true }) }).dblclick();
  const dialog = page.getByTestId("parts.dialog");
  const radius = dialog.getByRole("textbox", { name: "Radius" });
  await expect(radius).toHaveValue("1 mm");
  // With a message in it, which takes the most room it has. The stand-in refuses by the size alone; the kernel by the 2 mm wall.
  await radius.fill(real ? "1.5 mm" : "12 mm");
  await expect(dialog).toHaveAttribute("data-state", "failed", SLOW);
  await expect(page.getByTestId("parts.dialog.said")).toBeVisible();
  const hidden = () => dialog.evaluate((d) => {
    const foot = d.querySelector(".rw-feature-dialog__foot")!.getBoundingClientRect().top;
    return [...d.querySelectorAll<HTMLElement>('[data-testid="parts.dialog.field"]')].filter((f) => f.getBoundingClientRect().bottom > foot + 1).map((f) => f.dataset["field"]);
  });
  await expect.poll(hidden).toEqual([]);
  await expect(page.getByTestId("parts.dialog.more")).toBeHidden();
  const list = await listed(page);
  expect(list).toMatchObject({ barInPlace: true, barSeen: true });
  expect(list.seen).toContain("Fillet edges");
  // Nothing is under the bar, so nothing shades it.
  await expect(page.getByTestId("parts.features.list")).toHaveAttribute("data-end", "true");
  expect(list.above).toBe(16 - list.seen.length);

  // With less room still, the dialog says that it goes on, and goes there.
  await page.setViewportSize({ width: 1280, height: 680 });
  await expect(page.getByTestId("parts.dialog.more")).toBeVisible();
  await page.getByTestId("parts.dialog.more").click();
  await expect.poll(hidden).toEqual([]);
  await expect(page.getByTestId("parts.dialog.more")).toBeHidden();
});

test("the history and the part tabs close up to their arrows", async ({ page }) => {
  test.slow();
  test.skip(!(await openPart(page, night.aux, "carrier")), "the part's view needs a renderer");
  await page.setViewportSize({ width: 1280, height: 800 });
  for (const [strip, row] of [[".rw-history__strip", ".rw-history__steps"], [".rw-part-docs__strip", ".rw-part-docs__tabs"]] as const) {
    const gaps = () => page.locator(strip).evaluate((el, sel) => {
      const [first, last] = [el.firstElementChild!.getBoundingClientRect(), el.lastElementChild!.getBoundingClientRect()];
      const drawn = [...el.querySelector(sel)!.children].map((c) => c.getBoundingClientRect()).filter((r) => r.width > 0);
      const edges = [first.right, ...drawn.flatMap((r) => [r.left, r.right]), last.left];
      const out: number[] = [];
      for (let i = 0; i < edges.length; i += 2) out.push(edges[i + 1]! - edges[i]!);
      return { arrows: el.querySelectorAll(".rw-strip__arrow").length, widest: Math.max(...out), over: Math.min(...out), drawn: drawn.length };
    }, row);
    await expect.poll(gaps).toMatchObject({ arrows: 2 });
    for (const way of ["before", "after"]) {
      const arrow = page.locator(`${strip} .rw-strip__arrow[data-way="${way}"]`);
      for (;;) {
        const now = await gaps();
        expect(now.widest, strip).toBeLessThanOrEqual(12);
        expect(now.over, strip).toBeGreaterThanOrEqual(-1);
        expect(now.drawn).toBeGreaterThan(1);
        if (await arrow.isDisabled()) break;
        await arrow.click();
      }
    }
  }
});
