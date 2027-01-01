/**
 * The items of the Parts checklist (`tests/bar/cad/interaction-checklist.md`)
 * that no other spec holds whole to a real session with a real CAD worker: the
 * context menus (K14) and clearing the selection (K11), parameters and
 * expressions (K22), the shortcuts (K23) and a sketch the agent outdates
 * (K29). One server and one project serve them all; `checklist-map.json` says
 * which spec has each other item. Last, a sketch on a mate frame follows the
 * frame.
 */
import { expect, test, type Locator, type Page } from "@playwright/test";
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { REPO } from "./aux-project.ts";
import { Hand } from "./parts-by-hand.ts";
import { addPart, inSight, nightLaunch, openPart, real, shaped, things, workerHere, type NightLaunch } from "./parts-helpers.ts";

const SLOW = { timeout: 90_000 };
let night: NightLaunch;
test.skip(!real, "RW_CAD_WORKER names no CAD worker, and the stand-in makes blocks");
test.beforeAll(async () => void (night = await nightLaunch()));
test.afterAll(async () => night?.stop());
test.beforeEach(() => test.setTimeout(300_000));

const row = (page: Page, name: string): Locator => page.getByTestId("parts.feature").filter({ has: page.getByText(name, { exact: true }) });
const labels = (page: Page): Promise<string[]> => page.locator('[role="menu"] > li > button .rw-ui-menu__label').allTextContents();
const picked = (page: Page) => page.getByTestId("parts.picking");
const dialog = (page: Page) => page.getByTestId("parts.dialog");

/** What the session's own command says, over the project the page has open. */
function told(...args: string[]): Record<string, unknown> {
  const put = spawnSync(process.env["RW_SIDECAR_BIN"] ?? join(REPO, "target/rw-doubles/rocketwright"), ["-C", night.aux.dir, ...args, "--json"], { env: { ...process.env, RW_CAD_WORKER: workerHere() }, encoding: "utf8" });
  if (put.status !== 0) throw new Error(`${args.join(" ")}: ${put.stdout}${put.stderr}`);
  return JSON.parse(put.stdout) as Record<string, unknown>;
}

test("K11, K14: the menu of a face, an edge, a corner, a feature and the part has what applies to it, and a selection is cleared three ways", async ({ page }) => {
  test.skip(!(await openPart(page, night.aux, "sled")), "pointing at a part needs a renderer");
  const menu = async (at: { x: number; y: number }): Promise<string[]> => {
    await page.mouse.move(at.x, at.y);
    await page.mouse.click(at.x, at.y, { button: "right" });
    const all = await labels(page);
    await page.keyboard.press("Escape");
    return all;
  };
  const flat = await inSight(page, "face", /^Battery walls · outer face$/);
  const MAKER = ["Show Battery walls in the list", "Edit Battery walls…"];
  const common = ["Fit view", "Measure"];
  expect((await menu(flat.at)).filter((l) => l !== "Select other")).toEqual(["Select face", "Select body", ...MAKER, "New sketch on this face", "Fillet its edges…", "Plane from this face…", "Appearance", "View normal to", ...common]);
  // A round face is no place for a sketch or a plane, and cannot be looked at squarely.
  const round = await inSight(page, "face", /^Standoffs · round face/);
  expect((await menu(round.at)).filter((l) => l !== "Select other")).toEqual(["Select face", "Select body", "Show Standoffs in the list", "Edit Standoffs…", "Fillet its edges…", "Appearance", ...common]);
  const edge = await inSight(page, "edge", /^Battery walls · edge/);
  expect((await menu(edge.at)).filter((l) => l !== "Select other")).toEqual(["Select edge", "Select body", ...MAKER, "Fillet edge…", "Chamfer edge…", ...common]);
  const corner = await inSight(page, "vertex");
  const ofCorner = await menu(corner.at);
  for (const not of ["Fillet edge…", "Chamfer edge…", "Appearance", "View normal to", "New sketch on this face"]) expect(ofCorner).not.toContain(not);
  const box = (await page.getByTestId("parts.view").boundingBox())!;
  const empty = { x: box.x + 40, y: box.y + box.height - 60 };
  expect(await menu(empty)).toEqual(["Fit view", "Appearance", "Measure the part", "Section"]);
  // A feature: what it is decides, and where it stands.
  const onRow = async (name: string): Promise<string[]> => {
    await row(page, name).click({ button: "right" });
    const all = await labels(page);
    await page.keyboard.press("Escape");
    return all;
  };
  expect(await onRow("Standoffs")).toEqual(["Edit…", "Rename", "Roll to here", "Move up", "Move down", "Suppress", "Delete"]);

  const count = (n: number) => expect(picked(page)).toHaveAttribute("data-picked", String(n));
  for (const clear of [
    async () => page.mouse.click(empty.x, empty.y),
    async () => page.keyboard.press("Space"),
    async () => {
      await page.mouse.click(empty.x, empty.y, { button: "right" });
      await page.getByRole("menuitem", { name: "Clear selection" }).click();
    },
  ]) {
    await page.mouse.click(flat.at.x, flat.at.y);
    await page.mouse.click(edge.at.x, edge.at.y);
    await count(2);
    await clear();
    await count(0);
  }
});

test("K22: the table says each parameter's name, value and unit and rebuilds the part, and a dialog, a sketch and the table take expressions of the part's and the rocket's", async ({ page }) => {
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  const param = (name: string) => page.locator(`[data-testid="parts.param"][data-param="${name}"]`);
  await expect(page.getByTestId("parts.param")).toHaveCount(3);
  for (const [name, value] of [["sled_length", "150"], ["wall_height", "20"], ["wall_length", "70"]] as const) {
    await expect(param(name)).toContainText(name);
    await expect(param(name).locator("input")).toHaveValue(value);
    await expect(param(name)).toContainText("mm");
  }
  const size = (): number[] => {
    const { min_mm: low, max_mm: high } = told("part", "measure", "sled")["numbers"] as Record<"min_mm" | "max_mm", number[]>;
    return high.map((h, i) => h - low[i]!);
  };
  const put = async (name: string, value: string, comes: string): Promise<void> => {
    await param(name).locator("input").fill(value);
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("history.step").last()).toContainText(`Set ${name} to ${comes}`, SLOW);
    await shaped(page, "sled");
  };
  await put("sled_length", "160", "160 mm");
  expect(size()[0]).toBeCloseTo(160, 3);
  // One so long that it would leave the view is fitted to it again, from where it was looked at.
  const ends = async (): Promise<number> => (await things(page, "vertex")).filter((t) => t.at !== null).length;
  const before = await ends();
  const from = await page.getByTestId("parts.view-cube").getAttribute("data-view");
  await put("sled_length", "420", "420 mm");
  await expect.poll(ends, "its corners are in sight still").toBeGreaterThanOrEqual(before - 2);
  await expect(page.getByTestId("parts.view-cube")).toHaveAttribute("data-view", from!);
  // The rocket's, and the part's own by its bare name.
  await put("sled_length", "= c.electronics_bay.length - 120 mm", "= c.electronics_bay.length - 120 mm");
  expect(size()[0]).toBeCloseTo(160, 3);
  await put("wall_height", "= wall_length / 2", "= params.wall_length / 2");
  expect(size()[2]).toBeCloseTo(48, 3);

  await row(page, "Extrude plate").dblclick();
  await dialog(page).getByRole("textbox", { name: "Distance", exact: true }).fill("= sled_length / 40");
  await expect(dialog(page)).toHaveAttribute("data-state", "ready", SLOW);
  await page.keyboard.press("Escape");
  await row(page, "Switch position").dblclick();
  await expect(page.getByTestId("sketch")).toHaveAttribute("data-status", "full", SLOW);
  await page.getByTestId("sketch.dimension").first().dblclick();
  await page.getByTestId("sketch.field.input").fill("= wall_length / 10");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("sketch.dimension").first()).toHaveText(/^7/, SLOW);
  await page.getByTestId("sketch.dimension").first().dblclick();
  await page.getByTestId("sketch.field.input").fill("= no_such_name");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("sketch.field.why")).toHaveText("There is no parameter no_such_name.");
  await page.keyboard.press("Escape");
  await page.getByTestId("sketch.cancel").click();
  for (let i = 0; i < 4; i++) {
    const last = (await page.getByTestId("history.step").last().textContent())!;
    await page.getByTestId("header.undo").click();
    await expect(page.getByTestId("history.step").last()).not.toHaveText(last, SLOW).catch(() => undefined);
    await shaped(page, "sled");
  }
  await expect(param("sled_length").locator("input")).toHaveValue("150", SLOW);
});

test("K23: each shortcut opens its tool, the sheet lists them all, and none fires while something is typed", async ({ page }) => {
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  for (const [key, kind] of [["Shift+E", "extrude"], ["Shift+W", "revolve"], ["Shift+F", "fillet"]] as const) {
    await page.keyboard.press(key);
    await expect(dialog(page)).toHaveAttribute("data-kind", kind);
    await page.keyboard.press("Escape");
    await expect(dialog(page)).toHaveCount(0);
  }
  await page.keyboard.press("m");
  await expect(page.getByTestId("parts.measure")).toBeVisible();
  await page.keyboard.press("m");
  const cube = page.getByTestId("parts.view-cube");
  const wall = await inSight(page, "face", /^Battery walls · outer face$/);
  await page.mouse.click(wall.at.x, wall.at.y);
  await page.keyboard.press("n");
  await expect(cube).toHaveAttribute("data-view", /^(front|back)$/);
  await page.keyboard.press("Space");
  await page.keyboard.press("f");

  const field = page.locator('[data-testid="parts.param"] input').first();
  await field.focus();
  for (const k of ["Shift+E", "Shift+W", "Shift+F", "f", "n", "m", "l", "r", "c", "a", "d", "t", "q"]) await page.keyboard.press(k);
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByTestId("parts.measure")).toHaveCount(0);
  await page.keyboard.press("Escape");

  await page.keyboard.press("?");
  const keys = await page.getByTestId("parts.shortcut").locator("kbd, dt").allTextContents();
  const sheet = (await page.getByTestId("parts.shortcut").allTextContents()).join("\n");
  expect(keys.length).toBeGreaterThan(30);
  for (const what of ["Line", "Rectangle", "Circle", "Arc", "Dimension", "Trim", "construction", "Extrude", "Revolve", "Fillet", "Fit the part", "Look straight at", "Measure"]) expect(sheet).toContain(what);
  await page.keyboard.press("Escape");

  await page.keyboard.press("Shift+S");
  await page.getByTestId("sketch.planes").getByRole("button", { name: "Top plane, XY", exact: true }).click();
  const sketch = page.getByTestId("sketch");
  await expect(sketch).toBeVisible(SLOW);
  for (const [k, tool] of [["l", "line"], ["r", "rectangle"], ["c", "circle"], ["a", "arc"], ["d", "dimension"], ["t", "trim"]] as const) {
    await page.keyboard.press(k);
    await expect(sketch).toHaveAttribute("data-tool", tool);
  }
  await page.keyboard.press("q");
  await expect(page.getByTestId("sketch.construction")).toHaveAttribute("aria-pressed", "true");
  await page.getByTestId("sketch.cancel").click();
  await expect(sketch).toHaveCount(0);
});

test("K29: a sketch the agent outdates is kept and marked, goes on from the new part or is let go, and the session knows somebody draws", async ({ page }) => {
  test.skip(!(await openPart(page, night.aux, "carrier")), "the part's view needs a renderer");
  const hand = new Hand(page);
  const draft = () => (told("call", "part_edit", JSON.stringify({ part: "carrier", ops: [{ op: "rename_feature", feature: "Wire holes", name: "Holes for the wire" }], dry_run: true })) as { draft_open?: boolean }).draft_open;
  const begin = async (): Promise<void> => {
    await page.keyboard.press("Shift+S");
    await hand.plane("Front plane, XZ");
    await expect(page.getByTestId("sketch")).toBeVisible(SLOW);
    await hand.solved();
    await hand.shape("circle", "c", [[30, 40], [36, 40]], ["12"]);
  };
  await begin();
  await expect.poll(draft, SLOW).toBe(true);
  addPart(night.aux, "carrier", [{ op: "set_param", name: "carrier_length", value: "270 mm" }]);
  const stale = page.getByTestId("sketch.stale");
  await expect(stale).toContainText(/out of date/i, SLOW);
  await expect(page.getByTestId("sketch.curve")).toHaveCount(1);
  await expect(page.getByTestId("sketch.confirm")).toBeDisabled();
  await page.getByTestId("sketch.reapply").click();
  await expect(stale).toHaveCount(0, SLOW);
  await hand.solved();
  await expect(page.getByTestId("sketch.dimension")).toHaveText(/12/);
  await page.getByTestId("sketch.confirm").click();
  await expect(page.getByTestId("sketch")).toHaveCount(0, SLOW);
  await expect(row(page, "Sketch 1")).toHaveCount(1, SLOW);

  await begin();
  addPart(night.aux, "carrier", [{ op: "set_param", name: "carrier_length", value: "280 mm" }]);
  await expect(stale).toBeVisible(SLOW);
  await page.getByTestId("sketch.discard").click();
  await expect(page.getByTestId("sketch")).toHaveCount(0);
  await expect(row(page, "Sketch 2")).toHaveCount(0);
  await expect.poll(draft, SLOW).not.toBe(true);
});

test("a sketch on a mate frame's plane follows the frame when the part is rebuilt", async ({ page }) => {
  test.skip(!(await openPart(page, night.aux, "carrier")), "the part's view needs a renderer");
  const hand = new Hand(page);
  await hand.feature("Seat", () => hand.menu("Plane", "Mate frame"), async () => {
    const at = await hand.inSight("face", /^First flat · /);
    await hand.clickView(at, at.words);
  });
  await hand.sketch("Post outline", null, async () => {
    await hand.shape("post", "c", [[0, 0], [4, 1]], ["6"]);
  });
  await hand.feature("Post", () => page.keyboard.press("Shift+E"), async (d) => {
    await d.getByRole("textbox", { name: "Distance", exact: true }).fill("9");
    await d.getByRole("combobox", { name: "Operation", exact: true }).selectOption({ label: "Add" });
  });
  /** A point on the end of the post, which is 6 mm across and 9 mm high, and how far it is from `x` along the flat. */
  const top = (x: number): { off: number; z: number } => {
    const { names } = told("part", "names", "carrier", "--kind", "face", "--feature", "Post") as { names: { shape: string; at_mm: number[] }[] };
    const at = names.find((n) => n.shape === "plane")!.at_mm as [number, number, number];
    return { off: Math.hypot(at[0] - x, at[1]), z: at[2] };
  };
  const within = ({ off, z }: { off: number; z: number }) => {
    expect(off).toBeLessThan(3);
    expect(z).toBeCloseTo(18.2746 + 9, 2);
  };
  within(top(140));
  await page.getByRole("textbox", { name: "carrier_length", exact: true }).fill("200");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("history.step").last()).toContainText("Set carrier_length to 200 mm", SLOW);
  await shaped(page, "carrier");
  for (const f of await page.getByTestId("parts.feature").all()) await expect(f).toHaveAttribute("data-status", "ok", SLOW);
  // The middle of a flat that is 200 mm long.
  within(top(100));
});
