/**
 * Drawing a sketch in the browser over a session and a CAD worker: K01 to K09,
 * the tools the worker does, and the first sketch of an empty part. Every item
 * is asserted whole in `sketch.page.test.tsx`; here the numbers, the places and
 * what conflicts are the solver's own, so all but the first test want the real
 * worker (`RW_CAD_WORKER`).
 */
import { expect, test, type Locator, type Page } from "@playwright/test";
import { inSight, openPart, real, seededProject, shaped, things, type NightLaunch } from "./parts-helpers.ts";

let night: NightLaunch;
test.beforeEach(async () => {
  test.setTimeout(300_000);
  // The sled with its strap slots free to move along the walls' middle.
  night = await seededProject("s-parts-sketch", true);
});
test.afterEach(async () => night?.stop());

const SLOW = { timeout: 90_000 };
type At = readonly [number, number];
const row = (page: Page, name: string): Locator => page.getByTestId("parts.feature").filter({ has: page.getByText(name, { exact: true }) });
const sketch = (page: Page): Locator => page.getByTestId("sketch");
const curve = (page: Page, id: string): Locator => page.locator(`[data-testid="sketch.curve"][data-id="${id}"]`);
const curves = (page: Page, kind = ""): Locator => page.locator(`[data-testid="sketch.curve"]${kind === "" ? "" : `[data-kind="${kind}"]`}`);
const freedom = (page: Page): Locator => page.getByTestId("sketch.freedom");

/** Where a place of the sketch is on the page. */
async function on(page: Page, at: At): Promise<{ x: number; y: number }> {
  const p = await page.evaluate((a) => (window as unknown as { __rwParts: { sheet(at: readonly [number, number]): { x: number; y: number } | null } }).__rwParts.sheet(a), at);
  if (p === null) throw new Error(`no sketch is open to find ${at.join()} on`);
  return p;
}
/** The solver has answered. */
const solved = (page: Page): Promise<void> => expect(sketch(page)).not.toHaveAttribute("data-asking", /./, SLOW);
async function click(page: Page, at: At): Promise<void> {
  const p = await on(page, at);
  await page.mouse.move(p.x, p.y, { steps: 3 });
  await page.mouse.click(p.x, p.y);
}
async function hover(page: Page, at: At): Promise<void> {
  const p = await on(page, at);
  await page.mouse.move(p.x, p.y, { steps: 3 });
}
/** The middle of a curve, or a corner of its box (mm would hide a wrong plane). */
const middle = async (what: Locator): Promise<{ x: number; y: number }> => {
  const b = (await what.boundingBox())!;
  return { x: b.x + b.width / 2, y: b.y + b.height / 2 };
};
const near = (a: { x: number; y: number }, b: { x: number; y: number }, px = 2): void => {
  expect(Math.hypot(a.x - b.x, a.y - b.y), `${JSON.stringify(a)} is not ${JSON.stringify(b)}`).toBeLessThan(px);
};

/** Takes a tool from the row, from the menu of its family, or from that of what there is no room for. */
const FAMILY: Readonly<Record<string, string>> = { linear_pattern: "pattern", circular_pattern: "pattern", polygon: "rectangle", ellipse: "circle", import: "project" };
async function take(page: Page, id: string): Promise<void> {
  const shown = page.getByTestId(`sketch.tool.${id}`);
  if (await shown.isVisible()) return shown.click();
  const menu = page.getByTestId(`sketch.tool.${FAMILY[id] ?? "none"}.more`);
  await ((await menu.isVisible()) ? menu : page.getByTestId("sketch.tool.more")).click();
  await page.locator(`[role^="menuitem"][data-item="${id}"]`).click();
}

/** Opens the cradle's sketch from the list and waits until it is solved on its plane. */
async function openCradle(page: Page): Promise<void> {
  await row(page, "Battery cradle").dblclick();
  await expect(sketch(page)).toHaveAttribute("data-status", "under", SLOW);
  await solved(page);
}

test("K01 to K03: a face is picked for a sketch, a shape is drawn with its sizes typed, and it is kept, or let go and brought back", async ({ page }) => {
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  const before = await page.getByTestId("parts.feature").count();
  await page.keyboard.press("Shift+S");
  await expect(page.getByTestId("sketch.planes")).toBeVisible();
  await expect(page.getByTestId("sketch.tools")).toBeVisible();
  await expect(page.getByTestId("parts.tools")).toHaveCount(0);
  if (real) {
    const top = await inSight(page, "face", /^Extrude plate · top face/);
    await page.mouse.move(top.at.x, top.at.y, { steps: 2 });
    await page.mouse.click(top.at.x, top.at.y);
    await expect(page.getByTestId("sketch.plane")).toHaveText("on Extrude plate · top face");
  } else await page.getByTestId("sketch.planes.item").first().click();
  await expect(page.getByTestId("parts.view")).toHaveAttribute("data-sketch", "drawing");
  await solved(page);
  if (real) {
    // The sheet lies where the worker puts it: a corner of the plate is at the sketch's own numbers.
    await expect(page.getByTestId("parts.view-cube")).toBeVisible();
    const origin = await on(page, [0, 0]);
    near(origin, await middle(page.getByTestId("sketch.origin")));
    await page.keyboard.press("p");
    const edge = await inSight(page, "edge", /^Extrude plate · edge between the top and front faces/);
    await page.mouse.move(edge.at.x, edge.at.y, { steps: 3 });
    await page.mouse.click(edge.at.x, edge.at.y);
    await expect(curves(page)).toHaveCount(1, SLOW);
    const box = (await curves(page).boundingBox())!;
    near(edge.at, { x: Math.min(Math.max(edge.at.x, box.x), box.x + box.width), y: Math.min(Math.max(edge.at.y, box.y), box.y + box.height) });
    await page.keyboard.press("ControlOrMeta+z");
    await expect(curves(page)).toHaveCount(0, SLOW);
    await page.keyboard.press("Escape");
  }

  // The stand-in's part is a small cube, so its view is close up.
  const [a, b] = [await on(page, [0, 0]), await on(page, [1, 0])];
  const k = real ? 1 : 4 / (b.x - a.x);
  await page.keyboard.press("r");
  await click(page, [20 * k, -10 * k]);
  await hover(page, [55 * k, 12 * k]);
  await expect(page.getByTestId("sketch.live-size")).toHaveText(real ? /Width35 mm|Width3[45]\.\d+ mm/ : /^Width.+ mmHeight.+ mm$/);
  await click(page, [55 * k, 12 * k]);
  await solved(page);
  await expect(page.getByTestId("sketch.size")).toHaveCount(2);
  await page.keyboard.type("40");
  await page.keyboard.press("Tab");
  await page.keyboard.type("= wall_height");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("sketch.dimension")).toHaveCount(2, SLOW);
  await solved(page);
  if (real) {
    await expect(page.getByTestId("sketch.dimension").nth(1)).toHaveText(/^20/);
    const [w, h] = [await on(page, [0, 0]), await on(page, [40, 20])];
    await expect.poll(async () => (await curves(page, "line").nth(0).boundingBox())!.width).toBeGreaterThan(h.x - w.x - 2);
    await expect(freedom(page)).toHaveText("Degrees of freedom: 2");
  }

  await page.getByTestId("sketch.cancel").click();
  await expect(sketch(page)).toHaveCount(0);
  await expect(page.getByTestId("sketch.cancelled")).toContainText("was not saved");
  await page.getByTestId("sketch.restore").click();
  await expect(curves(page)).toHaveCount(4);
  await solved(page);
  await page.getByTestId("sketch.confirm").click();
  await expect(sketch(page)).toHaveCount(0, SLOW);
  await expect(page.getByTestId("parts.feature")).toHaveCount(before + 1, SLOW);
  // One step for the whole of it.
  await expect(page.getByTestId("history.step").last()).toContainText(/Draw Sketch \d/, SLOW);
});

test("K04, K05, K08, K09: what can move is moved, sized until nothing can, shown as driven, and what fights is named", async ({ page }) => {
  test.skip(!real, "the solver is the worker's");
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  await openCradle(page);
  await expect(freedom(page)).toHaveText("Degrees of freedom: 2");
  const free = page.locator('[data-testid="sketch.curve"][data-state="under"]');
  await expect(free).toHaveCount(10);
  await expect(page.getByTestId("sketch.legend")).toContainText("Under-constrained");

  // The slot goes along with the pointer, and only up and down: its middle is held over the walls'.
  const slot = curve(page, "l95");
  const was = await middle(slot);
  await page.mouse.move(was.x - 12, was.y);
  await page.mouse.down();
  await page.mouse.move(was.x + 10, was.y + 12, { steps: 4 });
  await page.mouse.move(was.x + 30, was.y + 24, { steps: 6 });
  await expect.poll(async () => (await middle(slot)).y - was.y).toBeGreaterThan(20);
  await page.mouse.up();
  await solved(page);
  const now = await middle(slot);
  expect(Math.abs(now.x - was.x)).toBeLessThan(1.5);
  expect(now.y - was.y).toBeGreaterThan(20);
  // The one change goes back by itself, and leaves the project's own steps alone.
  const steps = await page.getByTestId("history.step").count();
  await page.keyboard.press("ControlOrMeta+z");
  await solved(page);
  near(await middle(slot), was);
  await expect(page.getByTestId("history.step")).toHaveCount(steps);

  // From the line through the middle to the middle of each slot, 12 mm: with both nothing can move.
  for (const [side, left] of [[1, 1], [-1, 0]] as const) {
    await page.keyboard.press("d");
    await click(page, [100, 0]);
    await click(page, [113, side * (side === 1 ? 12 : 12)]);
    await click(page, [100, side * 6]);
    await expect(page.getByTestId("sketch.field.input")).toBeFocused();
    await page.keyboard.type("12 mm");
    await page.keyboard.press("Enter");
    await expect(freedom(page)).toHaveText(`Degrees of freedom: ${left}`, SLOW);
    await page.keyboard.press("Escape");
  }
  await expect(free).toHaveCount(0);

  // A size that already follows is offered as driven, and shows what it measures.
  const count = await page.getByTestId("sketch.dimension").count();
  await page.keyboard.press("d");
  await click(page, [90, 18]);
  await click(page, [90, 27]);
  await expect(page.getByTestId("sketch.twice")).toBeVisible(SLOW);
  await page.getByTestId("sketch.twice.driven").click();
  await expect(page.getByTestId("sketch.dimension")).toHaveCount(count + 1, SLOW);
  await expect(page.locator('[data-testid="sketch.dimension"][data-driven="true"]')).toHaveText(/^\(\d+(\.\d+)?\)$/);
  await page.keyboard.press("Escape");

  // Two that fight: both are in the list, and the drawing stays as it was.
  const wall = await middle(curve(page, "l67"));
  await page.getByTestId("sketch.constrain.perpendicular").click();
  await click(page, [90, 18]);
  await click(page, [90, -18]);
  await expect(sketch(page)).toHaveAttribute("data-status", "conflict", SLOW);
  const fights = page.getByTestId("sketch.conflict");
  await expect(page.getByTestId("sketch.conflicts")).toContainText("cannot all hold");
  await expect(fights, "what it fights with is named too").toHaveCount(4, SLOW);
  for (const said of await fights.allTextContents()) expect(said).not.toMatch(/\b[a-z]\d+\b/);
  near(await middle(curve(page, "l67")), wall);
  await expect(freedom(page)).toHaveText("Degrees of freedom: –");
  await fights.last().click();
  await expect(page.locator('[data-testid="sketch"] svg [data-picked="lit"]')).not.toHaveCount(0);
  await page.getByTestId("sketch.conflicts").getByText("Perpendicular").click();
  await page.keyboard.press("Delete");
  await expect(sketch(page)).toHaveAttribute("data-status", /^(full|over)$/, SLOW);
  await expect(freedom(page)).toHaveText("Degrees of freedom: 0");
  await page.getByTestId("sketch.confirm").click();
  await expect(sketch(page)).toHaveCount(0, SLOW);
  await expect(row(page, "Battery cradle")).toHaveAttribute("data-status", "ok");
  await shaped(page, "sled");
});

test("F takes in the numbers of a sketch with its drawing", async ({ page }) => {
  test.skip(!real, "the numbers stand where the solver has the drawing");
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  await openCradle(page);
  const canvas = page.getByTestId("parts.view").locator("canvas");
  const outside = async (): Promise<string[]> => {
    const all = (await canvas.boundingBox())!;
    const out: string[] = [];
    for (const d of await page.getByTestId("sketch.dimension").all()) {
      const b = await d.boundingBox();
      if (b === null || b.x < all.x || b.y < all.y || b.x + b.width > all.x + all.width || b.y + b.height > all.y + all.height) out.push((await d.textContent()) ?? "?");
    }
    return out;
  };
  // One that is put well off the drawing, by the keys that move it.
  const label = page.getByTestId("sketch.dimension").first();
  await label.focus();
  for (let i = 0; i < 80 && (await outside()).length === 0; i++) await page.keyboard.press("ArrowUp");
  expect(await outside()).toHaveLength(1);
  await page.keyboard.press("f");
  await expect.poll(outside).toEqual([]);
});

test("K06, K07: what is inferred is shown before the click, and a constraint goes on from either side", async ({ page }) => {
  test.skip(!real, "the solver is the worker's");
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  await page.keyboard.press("Shift+S");
  await page.getByTestId("sketch.planes.item").first().click();
  await solved(page);
  const inferred = page.getByTestId("sketch.inferred");
  const kinds = async (): Promise<string[]> => {
    await page.getByTestId("sketch.marks").click();
    const all = await page.getByTestId("sketch.mark").evaluateAll((m) => m.map((x) => (x as HTMLElement).dataset["type"]!));
    await page.getByTestId("sketch.marks").click();
    return all;
  };
  await page.keyboard.press("l");
  await click(page, [20, 30]);
  await hover(page, [60, 30.4]);
  await expect(inferred).toHaveAttribute("data-type", "horizontal");
  await click(page, [60, 30.4]);
  await solved(page);
  await hover(page, [60.4, 50]);
  await expect(inferred).toHaveAttribute("data-type", /vertical|perpendicular/);
  await click(page, [60.4, 50]);
  await solved(page);
  await page.keyboard.press("Escape");
  expect((await kinds()).toSorted()).toEqual(["horizontal", expect.stringMatching(/vertical|perpendicular/)]);

  // On the middle of the first line, and with Shift on nothing.
  await hover(page, [40, 30.3]);
  await expect(inferred).toHaveAttribute("data-type", "midpoint");
  await page.keyboard.down("Shift");
  await expect(inferred).toHaveCount(0);
  await page.keyboard.up("Shift");
  await expect(inferred).toHaveAttribute("data-type", "midpoint");
  await click(page, [40, 30.3]);
  await click(page, [47, 12]);
  await solved(page);
  await page.keyboard.press("Escape");
  expect(await kinds()).toContain("midpoint");

  // The constraint first, then the lines; and the lines first.
  await click(page, [80, 20]);
  await page.keyboard.press("l");
  await click(page, [80, 20]);
  await click(page, [90, 47]);
  await page.keyboard.press("Escape");
  await click(page, [100, 20]);
  await click(page, [116, 45]);
  await page.keyboard.press("Escape");
  await solved(page);
  await page.keyboard.press("Escape");
  await page.getByTestId("sketch.constrain.parallel").click();
  await click(page, [85, 33.5]);
  await click(page, [108, 32.5]);
  await solved(page);
  expect(await kinds()).toContain("parallel");
  await page.keyboard.press("Escape");
  await click(page, [30, 30]);
  const second = await middle(curves(page, "line").nth(3));
  await page.mouse.click(second.x, second.y);
  await page.getByTestId("sketch.constrain.equal").click();
  await solved(page);
  expect(await kinds()).toContain("equal");

  // Two that lie along each other are made square, from where neither way round is nearer.
  const drawn = await curves(page, "line").count();
  for (const y of [-12, -20]) {
    await page.keyboard.press("l");
    await page.keyboard.down("Shift");
    await click(page, [30, y]);
    await click(page, [60, y + 2]);
    await page.keyboard.up("Shift");
    await solved(page);
    await page.keyboard.press("Escape");
    await page.keyboard.press("Escape");
  }
  await click(page, [45, -11]);
  await click(page, [45, -19]);
  await page.getByTestId("sketch.constrain.perpendicular").click();
  await solved(page);
  await expect(sketch(page)).toHaveAttribute("data-status", "under");
  const [one, two] = [(await curves(page, "line").nth(drawn).boundingBox())!, (await curves(page, "line").nth(drawn + 1).boundingBox())!];
  const square = Math.abs(one.width * two.width - one.height * two.height) / (Math.hypot(one.width, one.height) * Math.hypot(two.width, two.height));
  expect(square, "they are square").toBeLessThan(0.02);
});

test("the worker's tools: trim, split, fillet, chamfer, offset, mirror and both patterns, each one change", async ({ page }) => {
  test.skip(!real, "the stand-in draws nothing");
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  await page.keyboard.press("Shift+S");
  await page.getByTestId("sketch.planes.item").first().click();
  await solved(page);
  const done = async (): Promise<void> => {
    await solved(page);
    await expect(page.getByTestId("sketch.error")).toHaveCount(0);
  };
  const tool = (id: string): Promise<void> => take(page, id);
  await page.keyboard.press("c");
  await click(page, [40, 0]);
  await click(page, [48, 3]);
  await solved(page);
  await page.keyboard.press("l");
  await click(page, [25, 6]);
  await click(page, [58, 5]);
  await solved(page);
  await page.keyboard.press("Escape");
  // The top of the circle, over the line.
  await page.keyboard.press("t");
  await click(page, [40, 8.5]);
  await done();
  await expect(curves(page, "arc")).toHaveCount(1);
  await expect(curves(page, "circle")).toHaveCount(0);
  await page.keyboard.press("ControlOrMeta+z");
  await expect(curves(page, "circle")).toHaveCount(1, SLOW);
  await solved(page);
  await tool("split");
  await click(page, [54, 5.12]);
  await done();
  await expect(curves(page, "line")).toHaveCount(2);

  await page.keyboard.press("r");
  await click(page, [80, -10]);
  await click(page, [110, 12]);
  await solved(page);
  await page.keyboard.press("Escape");
  await tool("fillet");
  await click(page, [110, 12]);
  await expect(page.getByTestId("sketch.form.radius")).toBeFocused();
  await page.getByTestId("sketch.form.radius").fill("4 mm");
  await page.keyboard.press("Enter");
  await done();
  await expect(curves(page, "arc")).toHaveCount(1);
  await tool("chamfer");
  await click(page, [80, -10]);
  await page.keyboard.press("Enter");
  await done();
  await expect(curves(page, "line")).toHaveCount(7);

  // The whole outline, on the side that is clicked.
  await tool("offset");
  await click(page, [95, -10]);
  await click(page, [95, -20]);
  await done();
  await expect(curves(page, "arc")).toHaveCount(2);
  await page.keyboard.press("ControlOrMeta+z");
  await expect(curves(page, "arc")).toHaveCount(1, SLOW);
  await solved(page);

  await tool("mirror");
  const circle = await on(page, [40, -8.55]);
  await page.mouse.click(circle.x, circle.y);
  await page.getByTestId("sketch.form.by").click();
  await click(page, [20, 0]);
  await page.getByTestId("sketch.form.apply").click();
  await done();
  await tool("linear_pattern");
  await page.mouse.click(circle.x, circle.y);
  await page.getByTestId("sketch.form.by").click();
  await click(page, [70, 0]);
  await page.getByTestId("sketch.form.spacing").fill("20 mm");
  await page.getByTestId("sketch.form.apply").click();
  await done();
  await expect(curves(page, "circle")).not.toHaveCount(1);
  const many = await curves(page, "circle").count();
  await tool("circular_pattern");
  await page.mouse.click(circle.x, circle.y);
  await page.getByTestId("sketch.form.by").click();
  // The end of the line: the origin is under the form on a small window.
  await click(page, [58, 5]);
  await page.getByTestId("sketch.form.apply").click();
  await done();
  expect(await curves(page, "circle").count()).toBeGreaterThan(many);
});

test("the first sketch of an empty part is drawn from the keyboard, and an outline that is open is saved and named by what needs it closed", async ({ page }) => {
  test.skip(!real, "the solver is the worker's");
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  await page.getByTestId("parts.new").click();
  await page.keyboard.type("Clip");
  await page.keyboard.press("Enter");
  await page.getByTestId("parts.view.start-sketch").click();
  await page.keyboard.press("Enter");
  await expect(sketch(page)).toBeVisible();
  const canvas = page.getByTestId("parts.view").locator("canvas");
  await canvas.focus();
  const go = async (key: string, times: number): Promise<void> => {
    for (let i = 0; i < times; i++) await page.keyboard.press(key);
  };
  await page.keyboard.press("l");
  await go("ArrowLeft", 12);
  await page.keyboard.press("Enter");
  await go("ArrowRight", 24);
  await page.keyboard.press("Enter");
  await expect(curves(page, "line")).toHaveCount(1);
  await solved(page);
  await go("ArrowUp", 14);
  await page.keyboard.press("Enter");
  await expect(curves(page, "line")).toHaveCount(2);
  await solved(page);
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("sketch.faults")).toHaveText("1 outline is open", SLOW);
  await page.keyboard.press("ControlOrMeta+Enter");
  await expect(sketch(page)).toHaveCount(0, SLOW);
  await expect(page.getByTestId("parts.feature")).toHaveCount(1, SLOW);
  // What needs a closed one says which is not.
  await page.keyboard.press("Shift+E");
  const said = page.getByTestId("parts.dialog.said");
  await expect(said).toContainText(/open|closed/i, SLOW);
  await expect(said).not.toContainText(/`|\b[lp]\d+\b/);
  await page.keyboard.press("Escape");
  // It goes on from where it was left.
  await row(page, "Sketch 1").dblclick();
  await expect(curves(page, "line")).toHaveCount(2);
  await solved(page);
  await page.keyboard.press("l");
  const [a, b] = await Promise.all([0, 2].map((i) => page.getByTestId("sketch.point").nth(i).boundingBox()));
  await page.mouse.click(b!.x + b!.width / 2, b!.y + b!.height / 2);
  await page.mouse.click(a!.x + a!.width / 2, a!.y + a!.height / 2);
  await solved(page);
  await expect(page.getByTestId("sketch.faults")).toHaveCount(0);
  await page.getByTestId("sketch.confirm").click();
  await expect(sketch(page)).toHaveCount(0, SLOW);
  await page.keyboard.press("Shift+E");
  await expect(page.getByTestId("parts.dialog")).toHaveAttribute("data-state", "ready", SLOW);
  await page.keyboard.press("Enter");
  await shaped(page, "clip");
  await expect.poll(async () => (await things(page, "face")).length, SLOW).toBe(5);
});

test("an ellipse, a spline, a polygon, a text and a DXF drawing are kept as they were drawn, and the part's own edge is in the sketch", async ({ page }) => {
  test.skip(!real, "the stand-in draws nothing");
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  await page.keyboard.press("Shift+S");
  await page.getByTestId("sketch.planes.item").first().click();
  await solved(page);
  const rest = async (): Promise<void> => {
    await solved(page);
    await expect(page.getByTestId("sketch.error")).toHaveCount(0);
    while ((await sketch(page).getAttribute("data-tool")) !== "select") await page.keyboard.press("Escape");
  };
  const paths = curves(page, "path");
  await take(page, "ellipse");
  for (const at of [[30, 0], [50, 0.2], [32, 9]] as const) await click(page, at);
  await rest();
  await page.keyboard.press("s");
  for (const at of [[60, -20], [75, -8], [90, -24], [110, -12]] as const) await click(page, at);
  await page.keyboard.press("Enter");
  await rest();
  await expect(paths).toHaveCount(2);
  await take(page, "polygon");
  await page.getByTestId("sketch.panel.sides").fill("5");
  for (const at of [[80, 15], [92, 15]] as const) await click(page, at);
  await rest();
  await expect(curves(page, "line")).toHaveCount(5);
  await take(page, "text");
  await expect(page.getByTestId("sketch.panel.text")).toBeFocused();
  await page.keyboard.type("Sled 42");
  await click(page, [105, 5]);
  await expect(paths, "the letters are the kernel's").toHaveCount(3, SLOW);
  await rest();

  await page.keyboard.press("p");
  const edge = await inSight(page, "edge", /top face/);
  await page.mouse.move(edge.at.x, edge.at.y, { steps: 3 });
  await expect(page.getByTestId("sketch.under")).toHaveCount(1);
  const before = await curves(page).count();
  await page.mouse.click(edge.at.x, edge.at.y);
  await expect(curves(page)).toHaveCount(before + 1, SLOW);
  await page.mouse.click(edge.at.x, edge.at.y);
  await expect(page.getByTestId("sketch.panel.why")).toHaveText("It is in the sketch already.", SLOW);
  await rest();

  await take(page, "import");
  const dxf = ["0 SECTION", "2 HEADER", "9 $INSUNITS", "70 1", "0 ENDSEC", "0 SECTION", "2 ENTITIES", "0 LWPOLYLINE", "90 4", "70 1", "10 0", "20 0", "10 2", "20 0", "42 1", "10 2", "20 1", "10 0", "20 1", "0 CIRCLE", "10 1", "20 0.5", "40 0.125", "0 ENDSEC", "0 EOF"].flatMap((l) => l.split(" ")).join("\n");
  await page.getByTestId("sketch.panel.file").setInputFiles({ name: "window.dxf", mimeType: "application/dxf", buffer: Buffer.from(dxf) });
  await expect(page.getByTestId("sketch.panel.what")).toHaveText("5 curves, 63.5 mm × 25.4 mm");
  await page.getByTestId("sketch.panel.apply").click();
  await expect(curves(page)).toHaveCount(before + 6, SLOW);
  await solved(page);
  await expect(page.getByTestId("sketch.error")).toHaveCount(0);
  const count = await curves(page).count();
  await page.getByTestId("sketch.confirm").click();
  await expect(sketch(page)).toHaveCount(0, SLOW);
  await expect(row(page, "Sketch 2")).toHaveAttribute("data-status", "ok", SLOW);
  await row(page, "Sketch 2").dblclick();
  await expect(curves(page)).toHaveCount(count, SLOW);
});

test("the bore of a tube of the rocket is taken into a sketch across it", async ({ page }) => {
  test.skip(!real, "the stand-in knows no rocket");
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  await page.keyboard.press("Shift+S");
  await page.getByTestId("sketch.planes.item").filter({ hasText: "YZ" }).first().click();
  await solved(page);
  await page.keyboard.press("p");
  await page.getByTestId("sketch.panel.component").selectOption("electronics_bay");
  await expect(page.getByTestId("sketch.panel.found")).toHaveAttribute("data-done", "true", SLOW);
  const bore = page.getByTestId("sketch.panel.outline").filter({ hasText: "Bore, fore end" });
  await bore.hover();
  await expect(page.getByTestId("sketch.ghost")).toHaveCount(1);
  await bore.click();
  await expect(curves(page, "circle")).toHaveCount(1, SLOW);
  // It is the rocket's and has nothing left to move.
  await expect(freedom(page)).toHaveText("Degrees of freedom: 0");
  // The fins are seen edge on from there.
  await page.getByTestId("sketch.panel.component").selectOption("fins");
  await expect(page.getByTestId("sketch.panel.none")).toContainText("Nothing of Fins can be seen from this sketch.", SLOW);
  await expect(page.getByTestId("sketch.panel.unseen").first()).toContainText(/^\d+ left out: /);
  await page.getByTestId("sketch.confirm").click();
  await expect(sketch(page)).toHaveCount(0, SLOW);
  await expect(row(page, "Sketch 2")).toHaveAttribute("data-status", "ok", SLOW);
});
