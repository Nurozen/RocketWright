/**
 * The keyboard audit of the Parts workspace (K30): every control has a name a
 * screen reader says, every control is reached by Tab or is moved to within
 * one that is, what answers only a pointer has a key that does the same, and a
 * part is made, changed and looked at with no pointer at all.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";
import { Hand } from "./parts-by-hand.ts";
import { nightLaunch, openPart, real, shaped, things, type NightLaunch } from "./parts-helpers.ts";

const SLOW = { timeout: 90_000 };
let night: NightLaunch;
test.skip(!real, "RW_CAD_WORKER names no CAD worker, and the stand-in makes blocks");
test.beforeAll(async () => void (night = await nightLaunch()));
test.afterAll(async () => night?.stop());
test.beforeEach(() => test.setTimeout(400_000));

const ROLES = new Set(["button", "link", "textbox", "searchbox", "combobox", "checkbox", "switch", "radio", "slider", "spinbutton", "tab", "option", "menuitem", "menuitemcheckbox", "menuitemradio", "treeitem", "application", "listbox", "tree", "tablist", "menu", "dialog", "toolbar", "group", "form"]);

/** What is on the page that can be used and has no name, as the browser tells it to a screen reader. */
async function nameless(page: Page): Promise<string[]> {
  const cdp = await page.context().newCDPSession(page);
  try {
    const { nodes } = (await cdp.send("Accessibility.getFullAXTree")) as { nodes: { ignored: boolean; role?: { value: string }; name?: { value: string }; backendDOMNodeId?: number }[] };
    const bad = nodes.filter((n) => !n.ignored && ROLES.has(n.role?.value ?? "") && !["group", "form"].includes(n.role!.value) && (n.name?.value ?? "").trim() === "");
    return Promise.all(
      bad.map(async (n) => {
        const { outerHTML } = (await cdp.send("DOM.getOuterHTML", { backendNodeId: n.backendDOMNodeId! })) as { outerHTML: string };
        return `${n.role!.value}: ${outerHTML.slice(0, 160)}`;
      }),
    );
  } finally {
    await cdp.detach();
  }
}

/** Of the workspace: what Tab cannot get to, and what answers the pointer and can have no focus. */
function outOfReach(): { unreached: string[]; pointerOnly: string[] } {
  const areas = [...document.querySelectorAll<HTMLElement>('[data-testid="parts.rail"], [data-testid="parts"], [data-testid="parts.tools"], [data-testid="sketch.tools"]')];
  const all = areas.flatMap((a) => [...a.querySelectorAll<HTMLElement>("*")]).filter((e) => e.checkVisibility({ visibilityProperty: true }));
  const say = (e: HTMLElement): string => `${e.tagName.toLowerCase()} ${e.dataset["testid"] ?? e.className?.toString().slice(0, 60)} ${e.getAttribute("aria-label") ?? e.textContent?.slice(0, 40) ?? ""}`.trim();
  const control = "button, input, select, textarea, a[href], [role='option'], [role='tab'], [role='slider'], [role='menuitem']";
  /** One of these has the focus for all, and the arrows go from one to the next. */
  const COMPOSITE = "[role='listbox'], [role='tablist'], [role='menu'], [role='tree']";
  const unreached = all.filter((e) => e.matches(control) && e.tabIndex < 0 && !e.matches(":disabled") && e.closest("[aria-hidden='true']") === null && e.closest(COMPOSITE)?.querySelector("[tabindex='0'], button:not([tabindex='-1'])") == null).map(say);
  const handlers = (e: HTMLElement): string[] => {
    const key = Object.keys(e).find((k) => k.startsWith("__reactProps$"));
    const props = key === undefined ? {} : (e as unknown as Record<string, Record<string, unknown>>)[key]!;
    return ["onClick", "onDoubleClick", "onPointerDown", "onMouseDown", "onContextMenu"].filter((h) => typeof props[h] === "function");
  };
  const pointerOnly = all.filter((e) => handlers(e).length > 0 && !e.matches(control) && e.tabIndex < 0 && e.closest("label, [aria-hidden='true']") === null).map((e) => `${say(e)} [${handlers(e).join()}]`);
  return { unreached: [...new Set(unreached)], pointerOnly: [...new Set(pointerOnly)] };
}

/** Goes on with Tab until `to` has the focus. */
async function tabTo(page: Page, to: Locator, way: "Tab" | "Shift+Tab" = "Tab"): Promise<void> {
  for (let i = 0; i < 160; i++) {
    if (await to.evaluate((e) => e === document.activeElement)) return;
    await page.keyboard.press(way);
  }
  throw new Error(`Tab does not get to ${String(to)}`);
}

test("K30: every control of the workspace has a name and can be reached with the keyboard, in each of its states", async ({ page }) => {
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  page.setDefaultTimeout(20_000);
  const hand = new Hand(page);
  const dialog = page.getByTestId("parts.dialog");
  const found: Record<string, unknown> = {};
  const seen: string[] = [];
  const audit = async (state: string): Promise<void> => {
    seen.push(state);
    const [names, reach] = [await nameless(page), await page.evaluate(outOfReach)];
    if (names.length + reach.unreached.length + reach.pointerOnly.length > 0) found[state] = { names, ...reach };
  };
  // What the audit has to find, planted: a button with no name that Tab passes by, and a box that only takes clicks.
  await page.evaluate(() => {
    const rail = document.querySelector('[data-testid="parts.rail"]')!;
    const [button, box] = [document.createElement("button"), document.createElement("div")];
    for (const e of [button, box]) e.dataset["testid"] = "planted";
    Object.assign(button, { tabIndex: -1 }).style.height = "9px";
    Object.assign(box, { __reactProps$planted: { onClick: () => undefined }, textContent: "x" });
    rail.append(button, box);
  });
  await audit("planted");
  expect(found["planted"]).toEqual({ names: [expect.stringMatching(/^button: .*planted/)], unreached: ["button planted"], pointerOnly: ["div planted x [onClick]"] });
  delete found["planted"];
  await page.evaluate(() => document.querySelectorAll('[data-testid="planted"]').forEach((e) => e.remove()));
  await audit("a part");
  await page.getByTestId("parts.params.add").click();
  await audit("a new parameter");
  await page.keyboard.press("Escape");
  await page.getByTestId("parts.features.filter").click();
  await audit("the list filtered");
  await page.getByTestId("parts.features.filter").click();
  await page.getByTestId("parts.section").click();
  await audit("a section");
  await page.getByTestId("parts.section").click();
  const edge = await hand.inSight("edge", /^Battery walls/);
  await page.mouse.click(edge.x, edge.y);
  await page.keyboard.press("m");
  await expect(page.getByTestId("parts.measure")).toHaveAttribute("data-state", "ready", SLOW);
  await audit("measuring an edge");
  await page.keyboard.press("m");
  await page.keyboard.press("Space");
  await page.mouse.click(edge.x, edge.y, { button: "right" });
  await audit("the view's menu");
  await page.keyboard.press("Escape");
  await page.getByTestId("parts.menu").click();
  await audit("the part's menu");
  await page.keyboard.press("Escape");
  await page.getByTestId("parts.views").click();
  await audit("the views");
  await page.keyboard.press("Escape");
  await page.keyboard.press("?");
  await audit("the shortcuts");
  await page.keyboard.press("Escape");
  await page.getByTestId("parts.bodies").click();
  await audit("STEP bodies");
  await page.keyboard.press("Escape");

  // Every tool's dialog.
  const tools = page.getByTestId("parts.tools");
  const kinds = await tools.locator('[data-testid^="parts.tool."]').evaluateAll((all) => all.map((e) => (e as HTMLElement).dataset["testid"]!).filter((id) => !/measure|shortcuts|\.sketch$/.test(id)));
  for (const id of kinds) {
    const button = page.getByTestId(id);
    const menu = (await button.getAttribute("aria-haspopup")) === "menu";
    await button.click();
    if (!menu) {
      await expect(dialog, id).toBeVisible();
      await audit(`${(await dialog.getAttribute("data-kind"))!}'s dialog`);
      await page.keyboard.press("Escape");
      await expect(dialog).toHaveCount(0);
      continue;
    }
    await audit(`${id}'s menu`);
    const items = await page.locator('[role="menu"] [role^="menuitem"]').allTextContents();
    await page.keyboard.press("Escape");
    for (const [i] of items.entries()) {
      await button.click();
      const item = page.locator('[role="menu"] [role^="menuitem"]').nth(i);
      if ((await item.getAttribute("aria-disabled")) === "true" || (await item.isDisabled())) {
        await page.keyboard.press("Escape");
        continue;
      }
      await item.click();
      await expect(dialog, items[i]).toBeVisible();
      await audit(`${(await dialog.getAttribute("data-kind"))!}'s dialog`);
      await page.keyboard.press("Escape");
      await expect(dialog).toHaveCount(0);
    }
  }

  await page.keyboard.press("Shift+S");
  await expect(page.getByTestId("sketch.planes")).toBeVisible();
  await audit("where a sketch goes");
  await hand.plane("Top plane, XY");
  await expect(page.getByTestId("sketch")).toBeVisible(SLOW);
  await hand.solved();
  await audit("an empty sketch");
  await page.keyboard.press("r");
  await hand.clickSheet([20, -20]);
  await hand.clickSheet([70, 15]);
  await expect(page.getByTestId("sketch.size")).toHaveCount(2);
  await audit("a rectangle's sizes");
  await page.keyboard.press("Tab");
  await page.keyboard.type("50");
  await page.keyboard.press("Enter");
  await hand.solved();
  await hand.rest();
  await page.getByRole("switch", { name: "Show constraints" }).click();
  await audit("a sketch's constraints");
  await page.getByTestId("sketch.dimension").first().dblclick();
  await audit("a size being changed");
  await page.keyboard.press("Escape");
  for (const tool of ["text", "fillet", "offset", "mirror", "linear_pattern", "circular_pattern", "polygon", "project"]) {
    const button = page.getByTestId(`sketch.tool.${tool}`);
    if (await button.isVisible()) await button.click();
    else {
      await page.getByTestId(tool === "polygon" ? "sketch.tool.rectangle.more" : "sketch.tool.more").click();
      await page.locator(`[role^="menuitem"][data-item="${tool}"]`).click();
    }
    await expect(page.getByTestId("sketch")).toHaveAttribute("data-tool", tool);
    await audit(`the sketch's ${tool}`);
  }
  await page.getByTestId("sketch.cancel").click();
  await expect(page.getByTestId("sketch")).toHaveCount(0);

  test.info().annotations.push({ type: "states", description: `${seen.length}: ${seen.join(", ")}` });
  expect(seen.length).toBeGreaterThan(35);
  expect(found).toEqual({});
});

test("K30: a part is made, changed, looked at and measured with the keyboard alone", async ({ page }) => {
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  page.setDefaultTimeout(20_000);
  const press = async (keys: string, times = 1): Promise<void> => {
    for (let i = 0; i < times; i++) await page.keyboard.press(keys);
  };
  const type = async (...fields: string[]): Promise<void> => {
    for (const [i, text] of fields.entries()) {
      if (i > 0) await press("Tab");
      await press("ControlOrMeta+a");
      await page.keyboard.type(text);
    }
    await press("Enter");
  };
  const view = page.getByTestId("parts.view");
  const canvas = view.locator("canvas");
  const sketch = page.getByTestId("sketch");
  const dialog = page.getByTestId("parts.dialog");
  const rows = page.getByTestId("parts.feature");
  const names = () => page.locator(".rw-feature-row__name").allTextContents();
  const solved = () => expect(sketch).not.toHaveAttribute("data-asking", /./, SLOW);
  const ready = () => expect(dialog).toHaveAttribute("data-state", "ready", SLOW);
  const made = (n: number) => expect(rows).toHaveCount(n, SLOW);

  // A part, and a size for it.
  await tabTo(page, page.getByTestId("parts.new"));
  await press("Enter");
  await type("Clip");
  await expect(view).toHaveAttribute("data-part", "clip", SLOW);
  await tabTo(page, page.getByTestId("parts.params.add"));
  await press("Enter");
  await type("depth", "12 mm");
  await expect(page.getByRole("textbox", { name: "depth", exact: true })).toHaveValue("12", SLOW);

  // A rectangle, from the top left to the bottom right of the middle of the view.
  await press("Escape");
  await press("Shift+S");
  await expect(page.getByTestId("sketch.planes.item").first()).toBeFocused();
  await press("Enter");
  await expect(sketch).toBeVisible(SLOW);
  await tabTo(page, canvas);
  await press("r");
  await press("ArrowLeft", 10);
  await press("ArrowUp", 6);
  await press("Enter");
  await press("ArrowRight", 22);
  await press("ArrowDown", 13);
  await press("Enter");
  await expect(page.getByTestId("sketch.size")).toHaveCount(2);
  await press("Tab");
  await type("40", "24");
  await solved();
  await expect(page.getByTestId("sketch.dimension")).toHaveText([/40/, /24/]);
  await press("Escape");
  // What can still move is taken hold of and moved.
  const free = await page.getByTestId("sketch.freedom").textContent();
  const corner = page.getByTestId("sketch.point").first();
  const was = await corner.evaluate((e) => [Number(e.getAttribute("cx")), Number(e.getAttribute("cy"))]);
  await canvas.focus();
  // The drawing point is where the rectangle ended; from there to its far corner and on.
  for (const way of ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"] as const) {
    for (let i = 0; i < 60 && (await sketch.locator('[data-testid="sketch.point"][data-over="true"]').count()) === 0; i++) await press(way);
    if ((await sketch.locator('[data-testid="sketch.point"][data-over="true"]').count()) > 0) break;
  }
  await press("g");
  await expect(page.getByTestId("sketch.hint")).toContainText("G lets go");
  await press("ArrowRight", 4);
  await press("g");
  await solved();
  await expect(page.getByTestId("sketch.freedom")).toHaveText(free!);
  expect(await corner.evaluate((e) => [Number(e.getAttribute("cx")), Number(e.getAttribute("cy"))])).not.toEqual(was);
  // A size is changed, and its number put elsewhere.
  const size = page.getByTestId("sketch.dimension").first();
  await tabTo(page, size);
  const at = (await size.boundingBox())!;
  await press("ArrowDown", 2);
  expect((await size.boundingBox())!.y).toBeGreaterThan(at.y + 8);
  await press("Enter");
  await type("44");
  await expect(size).toHaveText(/44/, SLOW);
  await solved();
  await press("ControlOrMeta+Enter");
  await made(1);

  // An extrude by its expression, then by its handle.
  await press("Shift+E");
  await expect(dialog).toBeVisible();
  await type("= depth / 2");
  await made(2);
  await expect(view).toHaveAttribute("data-state", "ready", SLOW);
  await tabTo(page, rows.last());
  await press("Enter");
  await ready();
  await press("ControlOrMeta+a");
  await page.keyboard.type("6");
  await ready();
  await tabTo(page, page.getByRole("slider", { name: "Distance handle" }));
  await press("ArrowUp");
  await ready();
  const distance = dialog.getByRole("textbox", { name: "Distance", exact: true });
  await expect(distance).not.toHaveValue(/^6( mm)?$/);
  await tabTo(page, page.getByTestId("parts.dialog.accept"), "Shift+Tab");
  await press("Enter");
  await expect(dialog).toHaveCount(0, SLOW);
  await expect(view).toHaveAttribute("data-state", "ready", SLOW);

  // An edge is stepped to in the view, and rounded from the menu that opens there.
  await tabTo(page, canvas);
  const faces = (await things(page, "face")).length;
  await press("ArrowRight", faces + 1);
  await expect(page.getByTestId("parts.picking")).toHaveAttribute("data-hover", "edge");
  await press("Shift+F10");
  await expect(page.getByRole("menuitem", { name: "Fillet edge…" })).toBeVisible();
  for (let i = 0; i < 20 && !(await page.getByRole("menuitem", { name: "Fillet edge…" }).evaluate((e) => e === document.activeElement)); i++) await press("ArrowDown");
  await press("Enter");
  await expect(dialog).toHaveAttribute("data-kind", "fillet");
  await ready();
  await press("Enter");
  await made(3);
  await expect(view).toHaveAttribute("data-state", "ready", SLOW);

  // The list: renamed, moved, switched off and on, the bar moved, one deleted.
  await tabTo(page, rows.last());
  await press("F2");
  await type("Soft edge");
  await expect.poll(async () => (await names()).at(-1), SLOW).toBe("Soft edge");
  await tabTo(page, page.getByTestId("parts.rollback"));
  await press("ArrowUp");
  await expect(page.getByTestId("parts.view.rolled")).toHaveText(`· rolled back to “${(await names()).at(-2)}”`, SLOW);
  await press("End");
  await expect(page.getByTestId("parts.view.rolled")).toHaveCount(0, SLOW);
  await tabTo(page, rows.last(), "Shift+Tab");
  await press("Shift+F10");
  for (let i = 0; i < 20 && !(await page.getByRole("menuitem", { name: "Suppress" }).evaluate((e) => e === document.activeElement)); i++) await press("ArrowDown");
  await press("Enter");
  await expect(rows.last()).toHaveAttribute("data-status", "suppressed", SLOW);
  await press("ControlOrMeta+z");
  await expect(rows.last()).toHaveAttribute("data-status", "ok", SLOW);
  await tabTo(page, rows.last(), "Shift+Tab");
  await press("Delete");
  await made(2);

  // Looked at: a standard view, turned, nearer, slid, cut, and measured.
  await shaped(page, "clip");
  const cube = page.getByTestId("parts.view-cube");
  await tabTo(page, page.getByTestId("parts.views"));
  await press("Enter");
  for (let i = 0; i < 10 && !(await page.getByRole("menuitemcheckbox", { name: "Top", exact: true }).evaluate((e) => e === document.activeElement)); i++) await press("ArrowDown");
  await press("Enter");
  await expect(cube).toHaveAttribute("data-view", "top");
  await tabTo(page, canvas);
  const where = async () => (await things(page, "face")).find((t) => t.at !== null)!.at!;
  const before = await where();
  await press("Alt+Shift+ArrowRight");
  await expect.poll(async () => (await where()).x - before.x).toBeGreaterThan(20);
  const spread = async () => {
    const all = (await things(page, "vertex")).flatMap((t) => (t.at === null ? [] : [t.at.x]));
    return Math.max(...all) - Math.min(...all);
  };
  const wide = await spread();
  await press("-", 2);
  await expect.poll(spread).toBeLessThan(wide * 0.85);
  await press("Shift+ArrowUp", 2);
  await expect(cube).toHaveAttribute("data-view", "turned");
  await press("f");
  await tabTo(page, page.getByTestId("parts.section"));
  await press("Space");
  await expect(view).toHaveAttribute("data-section", /^[xyz]$/);
  const cut = await view.getAttribute("data-section-at");
  await tabTo(page, page.getByTestId("section-bar").getByRole("slider"));
  await press("ArrowRight", 3);
  await expect(view).not.toHaveAttribute("data-section-at", cut!);
  await tabTo(page, page.getByTestId("parts.section"), "Shift+Tab");
  await press("Space");
  await tabTo(page, canvas);
  await press("ArrowRight");
  await press("Enter");
  await expect(page.getByTestId("parts.picking")).toHaveAttribute("data-picked", "1");
  await press("m");
  await expect(page.getByTestId("parts.measure").locator('[data-reading="area"] dd')).toHaveText(/mm²$/, SLOW);
  await press("m");
  await tabTo(page, canvas);
  await press("Space");
  await expect(page.getByTestId("parts.picking")).toHaveAttribute("data-picked", "0");
});
