/**
 * Custom parts by hand (bar B2): a drive that makes the electronics sled of the
 * brief (`tests/bar/cad/lit-rocket/brief.md`) from a project with no custom
 * part in it, and one that moves a hole of a part that is there, by clicking
 * and typing in what is on the page. Nothing here calls the session or the
 * page's store. The one thing it asks the page is where a place of the open
 * sketch, a face or an edge is on the screen, which a person sees
 * (`window.__rwParts`); it then checks that what is there can be clicked, and
 * throws when something lies over it.
 *
 * Every step has two tries. What it took is in `done`, and a step that fails
 * twice ends the drive: then a control is missing or misbehaves, and that is to
 * be mended in the page, not here.
 */
import { expect, type Locator, type Page } from "@playwright/test";

const SLOW = { timeout: 90_000 };
type At = readonly [number, number];
interface Spot {
  x: number;
  y: number;
}

export interface Done {
  stage: string;
  did: string;
  tries: number;
  /** What went wrong the first time, where there was one. */
  why?: string;
}

/** Most tries a step may take: the bar allows one retry. */
const TRIES = 2;

export class Hand {
  readonly done: Done[] = [];
  private stageName = "";

  readonly page: Page;
  /** Keeps a picture of the stage that was just finished. */
  readonly picture: (stage: string) => Promise<void>;

  constructor(page: Page, picture: (stage: string) => Promise<void> = async () => {}) {
    this.page = page;
    this.picture = picture;
  }

  /** What is done between two pictures. */
  async stage(name: string, work: () => Promise<void>): Promise<void> {
    this.stageName = name;
    await work();
    await this.picture(name);
  }

  /** One step; `again` puts back what a first try may have left half done. */
  async step(did: string, work: () => Promise<void>, again: () => Promise<void> = async () => {}): Promise<void> {
    let why: string | undefined;
    for (let tries = 1; ; tries++) {
      try {
        await work();
        this.done.push({ stage: this.stageName, did, tries, ...(why === undefined ? {} : { why }) });
        return;
      } catch (e) {
        why = e instanceof Error ? e.message : String(e);
        await this.picture(`${this.stageName}-failed-${this.done.length}-${tries}`);
        if (tries === TRIES) throw new Error(`${this.stageName}: could not ${did} in ${TRIES} tries: ${why}`, { cause: e });
        await again();
      }
    }
  }

  // ---- pointing -----------------------------------------------------------------------

  /** Clicks a place of the view, if the view is what is there. */
  async clickView({ x, y }: Spot, what: string): Promise<void> {
    await this.page.mouse.move(x, y, { steps: 4 });
    const over = await this.page.evaluate(([px, py]) => {
      const el = document.elementFromPoint(px!, py!);
      if (el?.closest('[data-testid="parts.view"]') == null) return el?.outerHTML.slice(0, 120) ?? "the edge of the window";
      // A panel, a field or a button that stands over the view.
      const own = el.closest("button, form, input, select, [data-sketch-panel], [data-testid='parts.view-cube']");
      return own === null ? null : own.outerHTML.slice(0, 120);
    }, [x, y]);
    if (over !== null) throw new Error(`${what} is under ${over}`);
    await this.page.mouse.click(x, y);
  }

  /** Where a place of the open sketch is (mm on its plane). */
  async onSheet(at: At): Promise<Spot> {
    const p = await this.page.evaluate((a) => (window as unknown as { __rwParts: { sheet(at: At): Spot | null } }).__rwParts.sheet(a), at);
    if (p === null) throw new Error(`no sketch is open to find ${at.join(", ")} on`);
    return p;
  }

  /** The thing in sight with these words; of several, the `nth`. */
  async inSight(kind: "face" | "edge", words: RegExp, nth = 0): Promise<Spot & { words: string }> {
    const all = await this.page.evaluate((k) => (window as unknown as { __rwParts: { topo(kind: string): { words: string; at: Spot | null }[] } }).__rwParts.topo(k), kind);
    const found = all.filter((t) => t.at !== null && words.test(t.words))[nth];
    if (found === undefined) throw new Error(`no ${kind} in sight is called ${String(words)}: ${all.map((t) => `${t.words}${t.at === null ? " (hidden)" : ""}`).join("; ")}`);
    return { ...found.at!, words: found.words };
  }

  /** Turns the part by the menu of views. */
  async look(from: string): Promise<void> {
    await this.page.getByTestId("parts.views").click();
    await this.page.getByRole("menuitemcheckbox", { name: from, exact: true }).click();
    await this.page.waitForTimeout(400);
  }

  // ---- a sketch ------------------------------------------------------------------------

  private get sheet(): Locator {
    return this.page.getByTestId("sketch");
  }
  async solved(): Promise<void> {
    await expect(this.sheet).not.toHaveAttribute("data-asking", /./, SLOW);
    await expect(this.page.getByTestId("sketch.error")).toHaveCount(0);
  }
  async clickSheet(at: At): Promise<void> {
    await this.clickView(await this.onSheet(at), `the place ${at.join(", ")} of the sketch`);
    await this.solved();
  }
  /** Puts down whatever tool is in hand. */
  async rest(): Promise<void> {
    for (let i = 0; i < 4 && (await this.sheet.getAttribute("data-tool")) !== "select"; i++) await this.page.keyboard.press("Escape");
    await expect(this.sheet).toHaveAttribute("data-tool", "select");
  }
  private async undoTo(curves: number, sizes: number): Promise<void> {
    await this.rest();
    for (let i = 0; i < 20; i++) {
      if ((await this.page.getByTestId("sketch.curve").count()) <= curves && (await this.page.getByTestId("sketch.dimension").count()) <= sizes) return;
      await this.page.getByTestId("sketch.undo").click();
      await this.solved();
    }
  }

  /** Draws a shape between places, and types its sizes as it asks for them. */
  async shape(title: string, tool: string, places: readonly At[], sizes: readonly string[]): Promise<void> {
    const [curves, dims] = [await this.page.getByTestId("sketch.curve").count(), await this.page.getByTestId("sketch.dimension").count()];
    await this.step(
      `draw the ${title}`,
      async () => {
        // A tool with a key, or one of those under More.
        if (tool.length === 1) await this.page.keyboard.press(tool);
        else {
          await this.page.getByRole("toolbar", { name: "Sketch tools" }).getByRole("button", { name: "More" }).click();
          await this.page.getByRole("menuitemcheckbox", { name: tool, exact: true }).click();
        }
        for (const at of places) await this.clickSheet(at);
        if (sizes.length === 0) return this.rest();
        await expect(this.page.getByTestId("sketch.size")).toHaveCount(sizes.length);
        for (const [i, size] of sizes.entries()) {
          if (i > 0) await this.page.keyboard.press("Tab");
          await this.page.keyboard.type(size);
        }
        await this.page.keyboard.press("Enter");
        await expect(this.page.getByTestId("sketch.dimension")).toHaveCount(dims + sizes.length, SLOW);
        await this.solved();
        await this.rest();
      },
      () => this.undoTo(curves, dims),
    );
  }

  /** Dimension: one or two things, the place of the number, and what it is to be. */
  async size(title: string, of: readonly (() => Promise<Spot>)[], label: At, value: string): Promise<void> {
    const [curves, dims] = [await this.page.getByTestId("sketch.curve").count(), await this.page.getByTestId("sketch.dimension").count()];
    await this.step(
      `give ${title} the size ${value}`,
      async () => {
        await this.page.keyboard.press("d");
        for (const spot of of) await this.clickView(await spot(), title);
        await this.clickView(await this.onSheet(label), `the number of ${title}`);
        await expect(this.page.getByTestId("sketch.field.input")).toBeFocused();
        await this.page.keyboard.press("ControlOrMeta+a");
        await this.page.keyboard.type(value);
        await this.page.keyboard.press("Enter");
        await expect(this.page.getByTestId("sketch.dimension")).toHaveCount(dims + 1, SLOW);
        await this.solved();
        await this.rest();
      },
      () => this.undoTo(curves, dims),
    );
  }

  /** A place of the sketch, to be picked from. */
  readonly at = (at: At) => (): Promise<Spot> => this.onSheet(at);
  /** The side of what is drawn that is furthest that way, a little off its middle. */
  readonly side = (way: "left" | "right" | "top" | "bottom") => async (): Promise<Spot> => {
    const lines = await this.page.locator('[data-testid="sketch.curve"][data-kind="line"]').evaluateAll((all) => all.map((e) => e.getBoundingClientRect()).map(({ x, y, width, height }) => ({ x, y, width, height })));
    const upright = way === "left" || way === "right";
    const of = lines.filter((b) => (upright ? b.width < b.height : b.height < b.width)).toSorted((a, b) => (upright ? a.x - b.x : a.y - b.y));
    const b = way === "left" || way === "top" ? of[0] : of.at(-1);
    if (b === undefined) throw new Error(`no line of the sketch is at its ${way}`);
    return { x: b.x + b.width * (upright ? 0.5 : 0.35), y: b.y + b.height * (upright ? 0.35 : 0.5) };
  };

  async constrain(title: string, of: readonly (() => Promise<Spot>)[]): Promise<void> {
    const free = await this.page.getByTestId("sketch.freedom").textContent();
    await this.step(
      `make it ${title.toLowerCase()}`,
      async () => {
        await this.page.getByRole("toolbar", { name: "Sketch tools" }).getByRole("button", { name: title, exact: true }).click();
        for (const spot of of) await this.clickView(await spot(), title);
        await expect(this.page.getByTestId("sketch.freedom")).not.toHaveText(free ?? "");
        await this.solved();
        await this.rest();
      },
      () => this.rest(),
    );
  }

  /** Opens a sketch on what `where` picks, or on the plane or frame that is chosen in the list where it is null, draws, holds it to having nothing left to move, and keeps it. */
  async sketch(name: string, where: (() => Promise<void>) | null, draw: () => Promise<void>): Promise<void> {
    const list = this.page.getByTestId("parts.feature");
    const before = await list.count();
    await this.step("start a sketch", async () => {
      await this.page.keyboard.press("Shift+S");
      if (where !== null) {
        await expect(this.page.getByTestId("sketch.planes")).toBeVisible();
        await where();
      }
      await expect(this.page.getByTestId("parts.view")).toHaveAttribute("data-sketch", "drawing");
      await this.solved();
    });
    await draw();
    await this.fit();
    await expect(this.page.getByTestId("sketch.freedom"), `${name} has nothing left to move`).toHaveText("Degrees of freedom: 0", SLOW);
    await expect(this.sheet).toHaveAttribute("data-status", "full");
    await this.picture(`${this.stageName}-sketch`);
    await this.step("keep the sketch", async () => {
      await this.page.getByRole("button", { name: "Confirm" }).click();
      await expect(this.sheet).toHaveCount(0, SLOW);
      await expect(list).toHaveCount(before + 1, SLOW);
    });
    await this.called(name);
  }
  async fit(): Promise<void> {
    await this.page.keyboard.press("f");
    await this.page.waitForTimeout(300);
  }

  plane(name: string): Promise<void> {
    return this.page.getByTestId("sketch.planes").getByRole("button", { name, exact: true }).click();
  }

  // ---- a feature ------------------------------------------------------------------------

  row(name: string): Locator {
    return this.page.getByTestId("parts.feature").filter({ has: this.page.getByText(name, { exact: true }) });
  }

  /** Gives the newest feature its name. */
  async called(name: string): Promise<void> {
    await this.step(`call it ${name}`, async () => {
      await this.page.getByTestId("parts.feature").last().click();
      await this.page.keyboard.press("F2");
      await this.page.getByTestId("parts.feature.name").fill(name);
      await this.page.keyboard.press("Enter");
      await expect(this.row(name)).toHaveCount(1, SLOW);
    });
  }

  /** Opens a tool's dialog, fills it in, sees that it builds, and takes it. */
  async feature(name: string, open: () => Promise<void>, fill: (dialog: Locator) => Promise<void>): Promise<void> {
    const dialog = this.page.getByTestId("parts.dialog");
    const list = this.page.getByTestId("parts.feature");
    const before = await list.count();
    await this.step(
      `make ${name}`,
      async () => {
        await open();
        await expect(dialog).toBeVisible();
        await fill(dialog);
        await expect(dialog).toHaveAttribute("data-state", "ready", SLOW);
        await this.page.getByTestId("parts.dialog.accept").click();
        await expect(dialog).toHaveCount(0, SLOW);
        await expect(list).toHaveCount(before + 1, SLOW);
        await expect(list.last()).toHaveAttribute("data-status", "ok", SLOW);
      },
      async () => {
        if (await dialog.isVisible()) await this.page.getByTestId("parts.dialog.cancel").click();
        await this.page.keyboard.press("Space");
      },
    );
    await this.called(name);
    await expect(this.page.getByTestId("parts.view")).toHaveAttribute("data-state", "ready", SLOW);
  }

  /** A tool that is one of several under its button. */
  async menu(family: string, name: string): Promise<void> {
    await this.page.getByTestId("parts.tools").getByRole("button", { name: family }).first().click();
    await this.page.getByRole("menuitem", { name, exact: true }).click();
  }
  tool(name: string): Promise<void> {
    return this.page.getByTestId("parts.tools").getByRole("button", { name, exact: true }).first().click();
  }
}

const set = (dialog: Locator, field: string, value: string): Promise<void> => dialog.getByRole("textbox", { name: field, exact: true }).fill(value);
const choose = async (dialog: Locator, field: string, value: string): Promise<void> => void (await dialog.getByRole("combobox", { name: field, exact: true }).selectOption({ label: value }));
/** Puts a thing into a field by its name in the field's list, unless what was picked before the tool is in it already. */
async function add(dialog: Locator, field: string, name: RegExp): Promise<void> {
  if ((await dialog.getByRole("group", { name: field, exact: true }).getByTestId("parts.dialog.ref").filter({ hasText: name }).count()) > 0) return;
  const list = dialog.getByRole("combobox", { name: `Add to ${field}`, exact: true });
  const labels = await list.locator("option").allTextContents();
  const label = labels.find((l) => name.test(l));
  if (label === undefined) throw new Error(`${field} offers nothing called ${String(name)}: ${labels.join("; ")}`);
  await list.selectOption({ label });
}

/** Picks edges of the part in the view, turned each time so that the edge can be seen. */
async function pickEdges(hand: Hand, edges: readonly (readonly [from: string, words: RegExp, nth?: number])[]): Promise<void> {
  const picked = hand.page.getByTestId("parts.dialog.ref");
  let from = "";
  for (const [i, [view, words, nth]] of edges.entries()) {
    if (view !== from) await hand.look(view);
    from = view;
    const at = await hand.inSight("edge", words, nth);
    await hand.clickView(at, at.words);
    await expect(picked).toHaveCount(i + 1);
  }
}

/** The sled of the brief, from a project that has no custom part. Leaves it open on the Parts page. */
export async function buildSled(hand: Hand): Promise<void> {
  const { page, at } = hand;
  /** The axes of a sketch, away from what is drawn. */
  const axis = { upright: (v: number) => at([0, v]), level: (u: number) => at([u, 0]) };

  await hand.stage("01-empty-part", async () => {
    await hand.step("open the Parts tab", async () => {
      await page.getByRole("tab", { name: "Parts", exact: true }).click();
      await expect(page.getByText("No custom parts yet")).toBeVisible(SLOW);
    });
    await hand.step("make a part called Sled", async () => {
      await page.getByRole("button", { name: "New part", exact: true }).click();
      await page.getByRole("textbox", { name: "Name", exact: true }).fill("Sled");
      await page.keyboard.press("Enter");
      await expect(page.getByTestId("parts.view")).toHaveAttribute("data-part", "sled", SLOW);
    });
    await hand.step("add the parameter sled_length", async () => {
      await page.getByRole("button", { name: "Add a parameter" }).click();
      await page.getByRole("textbox", { name: "Name of the new parameter" }).fill("sled_length");
      await page.getByRole("textbox", { name: "Value of the new parameter" }).fill("150 mm");
      await page.keyboard.press("Enter");
      await expect(page.getByRole("textbox", { name: "sled_length", exact: true })).toHaveValue("150", SLOW);
    });
  });

  await hand.stage("02-plate", async () => {
    await hand.sketch("Plate outline", () => hand.plane("Top plane, XY"), async () => {
      await hand.shape("plate", "r", [[15, -20], [75, 15]], ["= sled_length", "58"]);
      await hand.fit();
      await hand.constrain("Midpoint", [at([0, 0]), hand.side("left")]);
    });
    await hand.feature("Plate", () => page.keyboard.press("Shift+E"), async (dialog) => {
      await set(dialog, "Distance", "3");
      // Down, so that the top of the plate is where the sled is measured from.
      await dialog.getByRole("checkbox", { name: "Flip" }).check();
    });
  });

  await hand.stage("03-plate-corners", () =>
    hand.feature("Plate corners", () => page.keyboard.press("Shift+F"), async (dialog) => {
      await pickEdges(hand, [
        ["Left", /back and left faces/],
        ["Left", /left and front faces/],
        ["Right", /back and right faces/],
        ["Right", /front and right faces/],
      ]);
      await set(dialog, "Radius", "1");
    }),
  );

  await hand.stage("04-rails", async () => {
    await hand.sketch("Rail end", () => hand.plane("Right plane, YZ"), async () => {
      await hand.shape("rail", "c", [[22, -10], [26, -12]], ["11"]);
      await hand.fit();
      await hand.size("the rail's middle from the plate's", [at([22, -10]), axis.upright(10)], [11, 8], "20");
      await hand.size("the rail's middle under the top of the plate", [at([20, -10]), axis.level(8)], [32, -4], "7.5");
      await hand.shape("bore", "c", [[20, -7.5], [22.2, -7.5]], ["6.6"]);
    });
    await hand.feature("Rail", () => page.keyboard.press("Shift+E"), async (dialog) => {
      await set(dialog, "Distance", "= sled_length");
      await choose(dialog, "Operation", "Add");
    });
    await hand.feature("Other rail", () => hand.tool("Mirror"), async (dialog) => {
      await add(dialog, "Features", /^Rail$/);
      await add(dialog, "Plane", /XZ/);
    });
  });

  await hand.stage("05-standoffs", async () => {
    await hand.sketch("Standoff outline", () => hand.plane("Top plane, XY"), async () => {
      await hand.shape("standoff", "c", [[24, -18], [30, -22]], ["6"]);
      await hand.size("the standoff's middle from the near end", [at([24, -18]), axis.upright(20)], [12, 24], "16");
      await hand.size("the standoff's middle from the middle line", [at([16, -18]), axis.level(50)], [36, -8], "11.5");
    });
    await hand.feature("Standoff", () => page.keyboard.press("Shift+E"), async (dialog) => {
      await set(dialog, "Distance", "5");
      await choose(dialog, "Operation", "Add");
    });
    await hand.feature("Pilot hole", () => hand.tool("Hole"), async (dialog) => {
      await add(dialog, "Points", /^Standoff outline/);
      await set(dialog, "Diameter", "2.2");
      await dialog.getByRole("checkbox", { name: "Both sides" }).check();
    });
    await hand.feature("Standoffs", () => hand.menu("Pattern", "Linear pattern"), async (dialog) => {
      await add(dialog, "Features", /^Standoff$/);
      await add(dialog, "Features", /^Pilot hole$/);
      await add(dialog, "Direction", /^X axis/);
      await set(dialog, "Count", "2");
      await set(dialog, "Spacing", "58");
      await dialog.getByRole("checkbox", { name: "Second direction" }).check();
      await add(dialog, "Second direction", /^Y axis/);
      await set(dialog, "Second count", "2");
      await set(dialog, "Second spacing", "23");
    });
  });

  await hand.stage("06-battery-walls", async () => {
    await hand.sketch("Wall outline", () => hand.plane("Top plane, XY"), async () => {
      await hand.shape("wall", "r", [[84, 24], [130, 34]], ["70", "2"]);
      await hand.size("the wall from the middle line", [hand.side("bottom"), axis.level(40)], [60, 12], "18");
      await hand.size("the wall from the near end", [hand.side("left"), axis.upright(-20)], [40, -34], "= sled_length - 72 mm");
    });
    await hand.feature("Battery wall", () => page.keyboard.press("Shift+E"), async (dialog) => {
      await set(dialog, "Distance", "20");
      await choose(dialog, "Operation", "Add");
    });
    await hand.sketch("Slot outline", () => hand.plane("Top plane, XY"), async () => {
      await hand.shape("strap slot", "r", [[100, 6], [116, 15]], ["12", "3"]);
      await hand.size("the slot from the middle line", [hand.side("bottom"), axis.level(40)], [60, 4], "10.5");
      await hand.size("the slot from the near end", [hand.side("left"), axis.upright(-20)], [50, -34], "= sled_length - 43 mm");
    });
    await hand.feature("Strap slot", () => page.keyboard.press("Shift+E"), async (dialog) => {
      await choose(dialog, "Operation", "Remove");
      await choose(dialog, "Extent", "Through all");
      await dialog.getByRole("checkbox", { name: "Both sides" }).check();
    });
    await hand.feature("Other side", () => hand.tool("Mirror"), async (dialog) => {
      await add(dialog, "Features", /^Battery wall$/);
      await add(dialog, "Features", /^Strap slot$/);
      await add(dialog, "Plane", /XZ/);
    });
  });

  await hand.stage("07-switch-hole", async () => {
    await hand.sketch("Switch place", () => hand.plane("Top plane, XY"), async () => {
      await hand.shape("middle of the switch hole", "Point", [[9, 0]], []);
      await hand.size("the switch hole from the near end", [at([9, 0]), axis.upright(20)], [5, -14], "6");
    });
    await hand.feature("Switch hole", () => hand.tool("Hole"), async (dialog) => {
      await add(dialog, "Points", /^Switch place/);
      await set(dialog, "Diameter", "6.2");
    });
  });

  await hand.stage("08-rounded-walls", () =>
    hand.feature("Rounded walls", () => page.keyboard.press("Shift+F"), async (dialog) => {
      await pickEdges(hand, [
        ["Isometric", /wall · top outer edge/, 0],
        ["Isometric", /wall · top inner edge/, 0],
        ["Isometric", /wall · top outer edge/, 1],
        ["Isometric", /wall · top inner edge/, 1],
      ]);
      await set(dialog, "Radius", "1");
    }),
  );
}

/** Gives the open part's parameter another value in the table under its features. */
export async function setParameter(hand: Hand, name: string, value: string): Promise<void> {
  const { page } = hand;
  const field = page.getByRole("textbox", { name, exact: true });
  await hand.step(`set ${name} to ${value}`, async () => {
    await field.fill(value);
    await page.keyboard.press("Enter");
    await expect(field).toHaveValue(value, SLOW);
    await expect(page.getByText(`Set ${name} to ${value} mm`)).toBeVisible(SLOW);
    await expect(page.getByTestId("parts.view")).toHaveAttribute("data-state", "ready", SLOW);
  });
  await allBuilt(hand);
}

/** Every feature of the open part is built, as the list says. */
export async function allBuilt({ page }: Hand): Promise<void> {
  for (const f of await page.getByTestId("parts.feature").all()) await expect(f).toHaveAttribute("data-status", "ok", SLOW);
}

/** Writes the open part from Fabricate in these formats, and comes back to it. `answer` says where the next save dialog puts its file. */
export async function exportOpenPart(hand: Hand, name: string, formats: readonly string[], answer: (format: string) => Promise<void>, picture: string): Promise<void> {
  const { page } = hand;
  const ready = () => expect(page.getByTestId("fabricate-page")).toHaveAttribute("data-state", "ready", SLOW);
  await hand.step(`open ${name} in Fabricate`, async () => {
    await page.getByTestId("parts.menu").click();
    await page.getByTestId("parts.menu.export").click();
    await expect(page.getByTestId("fabricate.chip.part")).toHaveText(new RegExp(name), SLOW);
    await ready();
  });
  for (const format of formats) {
    await hand.step(`export it as ${format.toUpperCase()}`, async () => {
      await page.getByTestId(`fabricate.format.${format}`).click();
      await expect(page.getByTestId("fabricate.files.row")).toHaveAttribute("data-file", new RegExp(`\\.${format}$`), SLOW);
      await ready();
      await answer(format);
      await page.getByTestId("fabricate.export").click();
      await expect(page.locator('[data-testid="fabricate.result"][data-state="written"]')).toBeVisible(SLOW);
    });
    if (format === formats[0]) await hand.picture(picture);
    await hand.step("go back to the part", async () => {
      await page.getByTestId("fabricate.done").click();
      await expect(page.getByTestId("parts.view")).toHaveAttribute("data-state", "ready", SLOW);
    });
    if (format !== formats.at(-1)) {
      await hand.step(`open ${name} in Fabricate`, async () => {
        await page.getByTestId("parts.menu").click();
        await page.getByTestId("parts.menu.export").click();
        await ready();
      });
    }
  }
}

/** The carrier's wire holes 20 mm from its end instead of 15, by the one size in the sketch that places them. */
export async function moveWireHoles(hand: Hand): Promise<void> {
  const { page } = hand;
  await hand.stage("01-carrier", async () => {
    await hand.step("open the carrier", async () => {
      await page.getByRole("tab", { name: "Parts", exact: true }).click();
      await page.locator('[data-testid="parts.tab"][data-part="carrier"]').click();
      await expect(page.getByTestId("parts.view")).toHaveAttribute("data-part", "carrier", SLOW);
    });
    // The project comes with the part's numbers; its shape is made on each computer, by the session itself when it is quicker than the click.
    await hand.step("have its shape here", async () => {
      const build = page.getByRole("button", { name: "Build it here" });
      const ready = page.locator('[data-testid="parts.view"][data-state="ready"]');
      await expect(build.or(ready)).toBeVisible(SLOW);
      if (!(await ready.isVisible())) await build.click().catch(async (e: unknown) => {
        if (!(await ready.isVisible())) throw e;
      });
      await expect(page.getByTestId("parts.view")).toHaveAttribute("data-state", "ready", SLOW);
    });
  });
  const size = page.getByTestId("sketch.dimension");
  await hand.stage("02-wire-hole-at-20", async () => {
    await hand.step("open the sketch of the wire hole", async () => {
      await hand.row("Wire hole position").dblclick();
      await expect(size.filter({ hasText: /^15$/ })).toHaveCount(1, SLOW);
      await hand.solved();
      // The part behind it is the one without the holes this sketch makes.
      await expect(page.getByTestId("parts.view")).toHaveAttribute("data-showing", "before", SLOW);
      await expect(page.getByTestId("parts.view")).toHaveAttribute("data-state", "ready", SLOW);
    });
    await hand.step("change the size 15 to 20", async () => {
      await size.filter({ hasText: /^15$/ }).dblclick();
      await expect(page.getByTestId("sketch.field.input")).toBeFocused();
      await page.keyboard.type("20");
      await page.keyboard.press("Enter");
      await expect(size.filter({ hasText: /^20$/ })).toHaveCount(1, SLOW);
      await hand.solved();
    });
    await expect(page.getByTestId("sketch.freedom")).toHaveText("Degrees of freedom: 0");
  });
  await hand.stage("03-carrier-again", async () => {
    await hand.step("confirm it", async () => {
      await page.getByRole("button", { name: "Confirm" }).click();
      await expect(page.getByTestId("sketch")).toHaveCount(0, SLOW);
      // The part from before stays in view, every feature built, until the change is recorded.
      await expect(page.getByText("Change Wire hole position", { exact: true }).first()).toBeVisible(SLOW);
      await expect(page.getByTestId("parts.view")).toHaveAttribute("data-state", "ready", SLOW);
    });
    await allBuilt(hand);
  });
}
