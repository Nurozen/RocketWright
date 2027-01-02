/**
 * The shell at the smallest window the desktop app allows, in a real
 * browser: layout a unit test cannot see. `apps/desktop/src/main.ts` sets a
 * minimum width of 1024 and no minimum height; a 1024 x 768 display (the CI
 * runner's) leaves about 700 under the menu and title bars. There, with the
 * chat pane shown, English at the default text size:
 * - every page tab is reachable and takes a click: nothing lies over the tab
 *   rows, and a row too narrow for its tabs scrolls with the active one kept
 *   in view;
 * - the Export parts panel and Quick export reach every control by
 *   scrolling, and their primary button is always in sight; Quick export
 *   stays inside the viewport, clear of its toolbar and the history strip,
 *   and opens beside the menu it came from, never over it; on the
 *   Components page, whose profile strip is too short to hold it, it keeps
 *   to the window and shows whole.
 * The same holds at the default window.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";
import { join } from "node:path";
import { auxProject, REPO, type AuxProject } from "./aux-project.ts";

const WEB = process.env["RW_E2E_WEB_URL"] ?? "";
let aux: AuxProject;

test.beforeAll(async () => {
  aux = await auxProject(join(REPO, "fixtures/printable-kit"), "Printable kit");
});

test.afterAll(async () => {
  await aux?.stop();
});

const SIZES = [
  { width: 1024, height: 700 },
  { width: 1536, height: 1024 },
] as const;

async function open(page: Page, size: { width: number; height: number }, at = "01"): Promise<void> {
  await page.setViewportSize(size);
  await page.goto(`${WEB}?rpc=${encodeURIComponent(aux.rpc)}&http=${encodeURIComponent(aux.http)}&page=${at}`);
  await page.waitForFunction(() => (window as { __rwShell?: { status: string } }).__rwShell?.status === "ready");
  await expect(page.locator('[role="treeitem"][data-part="body"]')).toBeVisible();
  await expect(page.getByTestId("agent-pane")).toBeVisible();
}

/** Every corner of `target` is what a pointer would hit there: nothing clips or covers it. */
function fullyHit(target: Locator): Promise<boolean> {
  return target.evaluate((el) => {
    const r = el.getBoundingClientRect();
    if (r.width < 4 || r.height < 4) return false;
    const inset = 2;
    return [
      [r.left + inset, r.top + inset],
      [r.right - inset, r.top + inset],
      [r.left + inset, r.bottom - inset],
      [r.right - inset, r.bottom - inset],
    ].every(([x, y]) => {
      const hit = document.elementFromPoint(x!, y!);
      return hit !== null && (hit === el || el.contains(hit));
    });
  });
}

/** Nothing outside a tab row is drawn over it, and it stays inside its own column. */
async function rowClear(row: Locator, column: Locator): Promise<void> {
  const [r, c] = await Promise.all([row.boundingBox(), column.boundingBox()]);
  expect(r).not.toBeNull();
  expect(c).not.toBeNull();
  expect(r!.x).toBeGreaterThanOrEqual(c!.x - 0.5);
  expect(r!.x + r!.width).toBeLessThanOrEqual(c!.x + c!.width + 0.5);
  const covered = await row.evaluate((el) => {
    const b = el.getBoundingClientRect();
    const out: string[] = [];
    for (let x = b.left + 3; x < b.right - 3; x += 12) {
      const hit = document.elementFromPoint(x, b.top + b.height / 2);
      if (hit === null || !el.contains(hit)) out.push(`${Math.round(x)}: ${hit?.outerHTML.slice(0, 80) ?? "nothing"}`);
    }
    return out;
  });
  expect(covered, "something lies over the tab row").toEqual([]);
}

/** Clicks the local tab `label` (a real click: it fails if anything takes it) and checks it is the page now and in view. */
async function clickLocal(page: Page, label: string): Promise<void> {
  const tab = page.getByTestId("workspace.local-tab").filter({ hasText: label });
  await tab.click({ timeout: 5_000 });
  await expect(tab).toHaveAttribute("aria-selected", "true");
  // The active tab is kept in view: whole, with no scroll from the test.
  await expect.poll(() => fullyHit(tab)).toBe(true);
}

/** Each verdict phrase keeps its icon on the first line of its words, never on a line above them. */
async function iconsBesideWords(root: Locator): Promise<void> {
  const parts = await root.getByTestId("fit.part").evaluateAll((els) =>
    els.map((el) => {
      const range = document.createRange();
      range.selectNodeContents(el.lastChild!);
      const icon = el.querySelector("svg")!.getBoundingClientRect();
      const line = range.getClientRects()[0]!;
      return { text: el.textContent, right: icon.right, left: line.left, middle: (icon.top + icon.bottom) / 2, top: line.top, bottom: line.bottom };
    }),
  );
  expect(parts.length).toBeGreaterThan(0);
  for (const p of parts) {
    expect(p.left, `"${p.text}" follows its icon`).toBeGreaterThanOrEqual(p.right);
    expect(p.middle, `"${p.text}" on its icon's line`).toBeGreaterThan(p.top);
    expect(p.middle, `"${p.text}" on its icon's line`).toBeLessThan(p.bottom);
  }
}

for (const size of SIZES) {
  const at = `${size.width}x${size.height}`;

  test(`at ${at} every page tab takes a click, with the chat pane shown and with the Export parts panel open`, async ({ page }) => {
    await open(page, size);
    const localRow = page.locator(".rw-local-tabs");
    const work = page.getByTestId("workspace");
    await rowClear(localRow, work);
    const fit = await localRow.evaluate((el) => ({ scroll: el.scrollWidth, client: el.clientWidth }));
    test.info().annotations.push({ type: "local tab row", description: `${fit.scroll} px of tabs in ${fit.client} px` });
    const labels = await page.getByTestId("workspace.local-tab").allTextContents();
    expect(labels).toEqual(["Assembly", "Components", "Parts", "Configurations", "Fabricate"]);
    for (const label of labels) await clickLocal(page, label);
    // Fabricate's panel now covers the chat pane: the row is still whole, and every tab still takes a click.
    await expect(page.getByTestId("fabricate.panel")).toBeVisible();
    await rowClear(localRow, work);
    for (const label of ["Assembly", "Fabricate", "Configurations", "Fabricate", "Components", "Fabricate"]) await clickLocal(page, label);
    await rowClear(localRow, work);

    // The header's tabs: each one, and back to Design.
    const top = page.locator('.rw-tabs [role="tab"]');
    const names = await top.allTextContents();
    expect(names.length).toBeGreaterThan(1);
    for (const name of [...names, names[0]!]) {
      const tab = top.filter({ hasText: name });
      await tab.click({ timeout: 5_000 });
      await expect(tab).toHaveAttribute("aria-selected", "true");
      expect(await fullyHit(tab)).toBe(true);
    }
    await expect(localRow).toBeVisible();
    await rowClear(localRow, work);
  });

  test(`at ${at} the Export parts panel reaches every control and keeps its primary button in sight`, async ({ page }) => {
    await open(page, size);
    await page.locator('[role="treeitem"][data-part="body"]').click();
    await clickLocal(page, "Fabricate");
    const panel = page.getByTestId("fabricate.panel");
    await expect(panel).toBeVisible();
    await expect(page.getByTestId("fabricate.summary")).toHaveAttribute("data-state", /ready|warning/, { timeout: 60_000 });
    await iconsBesideWords(page.getByTestId("workspace"));
    await page.getByTestId("fabricate.advanced").click();
    const primary = page.getByTestId("fabricate.export");
    expect(await fullyHit(primary)).toBe(true);
    expect(await fullyHit(page.getByTestId("fabricate.cancel"))).toBe(true);
    const controls = panel.locator(".rw-agent-cover__body").locator("button:visible, input:visible, select:visible");
    const n = await controls.count();
    expect(n).toBeGreaterThan(10);
    for (let i = 0; i < n; i++) {
      const c = controls.nth(i);
      await c.scrollIntoViewIfNeeded();
      expect(await fullyHit(c), `control ${i}: ${await c.evaluate((e) => e.outerHTML.slice(0, 100))}`).toBe(true);
      expect(await fullyHit(primary), "the primary button stays in sight").toBe(true);
    }
    // The page's own tab row is still whole under the panel.
    await rowClear(page.locator(".rw-local-tabs"), page.getByTestId("workspace"));
  });

  test(`at ${at} Quick export reaches every control and keeps its primary button in sight`, async ({ page }) => {
    await open(page, size);
    await page.locator('[role="treeitem"][data-part="fins"]').click({ button: "right" });
    await page.getByTestId("tree.context-menu.quick-export").click();
    const flyout = page.getByTestId("quick-export");
    await expect(flyout).toHaveAttribute("data-state", "ready", { timeout: 60_000 });
    const primary = page.getByTestId("quick-export.choose-folder");
    expect(await fullyHit(primary)).toBe(true);
    // It stays inside the viewport's height, clear of the view toolbar and the history strip below.
    const [box, viewport, toolbar, history] = await Promise.all(
      [page.getByTestId("tree.context-menu.quick-export.panel"), page.locator('[data-rw-region="viewport"]'), page.getByTestId("viewport-toolbar"), page.getByTestId("history-strip")].map((l) => l.boundingBox()),
    );
    expect(box && viewport && toolbar && history).not.toBeNull();
    expect(box!.y).toBeGreaterThanOrEqual(viewport!.y);
    expect(box!.y + box!.height).toBeLessThanOrEqual(viewport!.y + viewport!.height + 0.5);
    for (const below of [toolbar!, history!]) expect(box!.y + box!.height, "above the toolbar and the history strip").toBeLessThanOrEqual(below.y + 0.5);
    // The summary and the settings wrap only between phrases: no unit or "each" starts a line alone.
    const phraseLines = await flyout.locator(".rw-qx__summary .rw-phrase, .rw-qx__settings .rw-phrase").evaluateAll((els) =>
      els.map((el) => {
        const range = document.createRange();
        range.selectNodeContents(el);
        return { text: el.textContent, lines: new Set([...range.getClientRects()].map((r) => Math.round(r.top))).size };
      }),
    );
    expect(phraseLines.length).toBeGreaterThan(2);
    for (const p of phraseLines) expect(p.lines, `"${p.text}" on one line`).toBe(1);
    // The header: the size on one line, the volume on the next, and no separator left at a line's end.
    const summary = await flyout.getByTestId("quick-export.summary.line").evaluateAll((els) => els.map((el) => ({ text: el.textContent ?? "", top: el.getBoundingClientRect().top })));
    expect(summary.map((l) => l.text)).toEqual([expect.stringMatching(/ mm$/), expect.stringMatching(/ mm³( each)?$/)]);
    expect(summary[1]!.top, "the volume under the size").toBeGreaterThan(summary[0]!.top);
    for (const l of summary) expect(l.text).not.toMatch(/·/);
    await iconsBesideWords(flyout);
    // Beside the menu it opened from, never over it.
    const menu = await page.locator('[role="menu"]').boundingBox();
    expect(menu).not.toBeNull();
    expect(box!.x, "the flyout opens beside its menu").toBeGreaterThanOrEqual(menu!.x + menu!.width - 0.5);
    const controls = flyout.locator("button:visible");
    const n = await controls.count();
    expect(n).toBeGreaterThan(5);
    for (let i = 0; i < n; i++) {
      const c = controls.nth(i);
      await c.scrollIntoViewIfNeeded();
      expect(await fullyHit(c), `control ${i}: ${await c.evaluate((e) => e.outerHTML.slice(0, 100))}`).toBe(true);
      expect(await fullyHit(primary), "the primary button stays in sight").toBe(true);
    }
  });

  test(`at ${at} on the Components page Quick export keeps to the window and shows whole`, async ({ page }) => {
    await open(page, size, "02");
    await page.locator('[role="treeitem"][data-part="body"]').click({ button: "right" });
    await page.getByTestId("tree.context-menu.quick-export").click();
    const flyout = page.getByTestId("quick-export");
    await expect(flyout).toHaveAttribute("data-state", "ready", { timeout: 60_000 });
    // The profile strip is a viewport region too, but a short band: the flyout is not squeezed into it.
    const body = await flyout.locator(".rw-qx__body").evaluate((el) => ({ client: el.clientHeight, scroll: el.scrollHeight }));
    expect(body.client, "the flyout's body shows whole").toBeGreaterThanOrEqual(body.scroll - 1);
    const [box, menu] = await Promise.all([page.getByTestId("tree.context-menu.quick-export.panel").boundingBox(), page.locator('[role="menu"]').boundingBox()]);
    expect(box!.x).toBeGreaterThanOrEqual(menu!.x + menu!.width - 0.5);
    expect(await fullyHit(page.getByTestId("quick-export.choose-folder"))).toBe(true);
  });
}
