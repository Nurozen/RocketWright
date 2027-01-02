/**
 * A custom part placed from the Assembly tab in the browser (K27), and one
 * design history for everything done to a part (K26), with a session and a CAD
 * worker behind the page. Both items are asserted in detail in
 * `placement.page.test.tsx`. The stand-in worker's parts are small cubes, so
 * what they fit and meet is asked for only with `RW_CAD_WORKER`.
 */
import { expect, test, type Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { parse } from "smol-toml";
import { clickPart, openPart, real, seededProject, type NightLaunch } from "./parts-helpers.ts";
import { chip, frames, row, saveArtifact, viewport, vp, WEB } from "./viewport-helpers.ts";

const SLOW = { timeout: 90_000 };
interface Mate {
  component: string;
  frame: string;
}
interface Rocket {
  c: Record<string, { attach?: Record<string, unknown>; mount?: Record<string, unknown> }>;
}

let night: NightLaunch;
test.beforeEach(async () => {
  // Without a graphics card, every new cut and light has its shaders made by the processor: most of the time goes there.
  test.setTimeout(600_000);
  night = await seededProject("s-assembly-custom");
});
test.afterEach(async () => night?.stop());

const placement = (page: Page) => page.getByTestId("placement");
const written = (id: string) => (parse(readFileSync(join(night.aux.dir, "rocket.rw.toml"), "utf8")) as unknown as Rocket).c[id];
const steps = (page: Page) => page.getByTestId("history.step");

/** Turns the rocket side on and cuts it, so that what is inside can be clicked. */
async function openCut(page: Page): Promise<void> {
  await page.goto(`${WEB}?rpc=${encodeURIComponent(night.aux.rpc)}&http=${encodeURIComponent(night.aux.http)}&page=01`);
  await expect(viewport(page)).toHaveAttribute("data-ready", "true", { timeout: 60_000 });
  await expect(viewport(page)).not.toHaveAttribute("data-not-drawn", /./, SLOW);
  await page.getByTestId("toolbar.section").click();
  await chip(page, "Side").click();
  await expect(viewport(page)).toHaveAttribute("data-view", "side");
  await frames(page, 3);
}

async function openPlacement(page: Page, id: string): Promise<void> {
  await row(page, id).click();
  await page.getByTestId("insp.placement").click();
  await expect(placement(page)).toHaveAttribute("data-part", id);
}

/** Where on the screen a click places the part on `want`: what the page itself says of each point. */
async function pointOn(page: Page, want: Mate): Promise<{ x: number; y: number }> {
  const box = (await viewport(page).boundingBox())!;
  const at = await page.evaluate(
    ([{ x, y, width, height }, { component, frame }]) => {
      const { mateAt } = (window as unknown as { __rwViewport: { mateAt(x: number, y: number): { component: string; frame: string } | null } }).__rwViewport;
      const here = (px: number, py: number) => {
        const m = mateAt(px, py);
        return m !== null && m.component === component && m.frame === frame && document.elementFromPoint(px, py)?.tagName === "CANVAS";
      };
      for (let py = y + 4; py < y + height; py += 4) {
        for (let px = x + 4; px < x + width; px += 4) if (here(px, py) && here(px + 1, py + 1)) return { x: px, y: py };
      }
      return null;
    },
    [box, want] as const,
  );
  if (at === null) throw new Error(`nothing in the view places a part on ${want.component}.${want.frame}`);
  return at;
}

/** What the comparison of the shapes came to, once it has. */
async function verdict(page: Page): Promise<string> {
  const line = page.getByTestId("assembly.interference");
  await expect(line).not.toHaveAttribute("data-tone", "wait", SLOW);
  return (await line.getAttribute("data-tone"))!;
}

test("K27: a custom part is marked in the tree, placed by a click in the view, and its balance and interference are said", async ({ page }) => {
  await openCut(page);
  for (const id of ["carrier", "light_strip", "sled"]) await expect(row(page, id).getByTestId("tree.custom")).toContainText("Custom");
  await expect(row(page, "payload_tube").getByTestId("tree.custom")).toHaveCount(0);
  const line = (what: string) => page.getByTestId(`assembly.${what}`);
  await expect(line("mass")).toHaveText(/^Mass [\d,.]+ g$/);
  const cg = await line("cg").textContent();
  if (real) expect(await verdict(page)).toBe("good");
  const before = await steps(page).count();

  await openPlacement(page, "sled");
  await expect(page.getByTestId("placement.on")).toHaveText("Electronics bay · middle");
  if (real) await expect(page.getByTestId("placement.fit")).toContainText(/Fits, [\d.]+ mm sideways to [A-Z][a-z]/);

  if ((await vp<string>(page, "backend")) === "none") {
    // Nothing is drawn, so nothing can be clicked: from the list instead.
    await page.getByTestId("placement.on-list").selectOption("airframe.mid");
  } else {
    // Each kind that can be picked: a wall, the line down the middle, and a frame of another part.
    await page.getByTestId("placement.on").click();
    await expect(page.getByTestId("placement.picking")).toBeVisible();
    for (const want of [{ component: "airframe", frame: "bore" }, { component: "airframe", frame: "axis" }, { component: "carrier", frame: "f45" }]) await pointOn(page, want);
    const at = await pointOn(page, { component: "airframe", frame: "mid" });
    await page.mouse.move(at.x, at.y);
    await expect(page.getByTestId("vp.mate-tip")).toHaveText("Airframe · middle");
    saveArtifact("placed", "picking.png", (await page.screenshot()).toString("base64"));
    await page.mouse.click(at.x, at.y);
    await expect(page.getByTestId("placement.picking")).toHaveCount(0);
  }
  await expect(placement(page)).toHaveAttribute("data-on", "airframe.mid");
  await expect(placement(page)).toHaveAttribute("data-state", "edited");
  // Seen before it is written: the balance moves aft, and the shapes are being compared.
  await expect(line("cg")).toHaveText(/ aft$/);
  await expect(line("stability")).toHaveText(/ −\d/);
  await expect(page.getByTestId("placement.interference")).toContainText("Checking");
  expect(written("sled")!.attach).toEqual({ to: "electronics_bay.mid", at: "mid" });

  const offset = page.getByTestId("placement.x");
  await offset.fill("-12");
  await offset.press("Enter");
  await expect(offset).toHaveValue("-12 mm");
  // What it meets there is said before the tick: the motor mount and its forward ring.
  if (real) {
    expect(await verdict(page)).toBe("bad");
    await expect(page.getByTestId("placement.interference")).toContainText(/^Interference\s*Overlaps .+ and /);
    expect(written("sled")!.attach).toEqual({ to: "electronics_bay.mid", at: "mid" });
  }
  await offset.press("Enter");
  await expect(placement(page)).toHaveCount(0, SLOW);
  await expect.poll(() => written("sled")!.attach).toEqual({ to: "airframe.mid", at: "mid", offset: "-12 mm" });
  await expect(steps(page)).toHaveCount(before + 1, SLOW);
  await expect(line("cg")).toHaveText(/ aft$/, SLOW);
  if (real) {
    expect(await verdict(page)).toBe("bad");
    await expect(line("interference")).toHaveText("Electronics sled overlaps 2 parts");
  }

  await page.getByTestId("header.undo").click();
  await expect.poll(() => written("sled")!.attach, SLOW).toEqual({ to: "electronics_bay.mid", at: "mid" });
  await expect(line("cg")).toHaveText(cg!, SLOW);
  if (real) expect(await verdict(page)).toBe("good");
});

test("K27: a part goes on any face of a component, which is named and lit under the pointer", async ({ page }) => {
  test.skip(!real, "the stand-in lists no face that is not a frame too");
  await openCut(page);
  test.skip((await vp<string>(page, "backend")) === "none", "the view needs a renderer");
  await openPlacement(page, "carrier");
  await page.getByTestId("placement.on").click();
  // The faces of a component come from the session, one component at a time.
  const face: Mate = { component: "nose", frame: "aft bore" };
  let at = { x: 0, y: 0 };
  await expect(async () => void (at = await pointOn(page, face))).toPass(SLOW);
  await page.mouse.move(at.x, at.y);
  await expect(page.getByTestId("vp.mate-tip")).toHaveText("Nosecone · aft bore");
  saveArtifact("placed", "face.png", (await page.screenshot()).toString("base64"));
  await page.mouse.click(at.x, at.y);
  await expect(placement(page)).toHaveAttribute("data-on", "nose.aft bore");
  // It is drawn where it would go before anybody has measured the face: the balance moves with it.
  await expect(page.getByTestId("vp.mate")).toHaveCount(1);
  await expect(page.getByTestId("assembly.cg")).toHaveText(/ forward$/, SLOW);
  const box = async () => Object.values(await vp<{ min: number[]; max: number[] }>(page, "bodyBox", "carrier")).flat();
  const before = await box();
  await page.getByTestId("placement.accept").click();
  await expect(placement(page)).toHaveCount(0, SLOW);
  // And the written one goes nowhere else.
  await expect(viewport(page)).not.toHaveAttribute("data-not-drawn", /./, SLOW);
  const after = await box();
  expect(after).toHaveLength(6);
  after.forEach((v, i) => expect(v).toBeCloseTo(before[i]!, 6));
  await expect.poll(() => written("carrier")!.mount).toEqual({ frame: "mid", on: { component: "nose", face: "aft bore", label: expect.stringContaining("aft bore") } });
  await openPlacement(page, "carrier");
  await expect(page.getByTestId("placement.on")).toHaveText("Nosecone · aft bore");
});

test("a part being placed is seen in what it goes in, named at every size, with the whole rocket at hand", async ({ page }) => {
  await openCut(page);
  test.skip((await vp<string>(page, "backend")) === "none", "the view needs a renderer");
  await openPlacement(page, "carrier");
  const inView = (id: string) => page.locator(`[data-testid="vp.leader-label"][data-part="${id}"]`);
  // Everything the plane passes by is said, and the tick agrees with what the section shows.
  await expect(page.getByTestId("section-bar.note")).toHaveText("Light carrier and Light strip shown whole");
  await expect(page.getByTestId("toolbar.show-internals")).toBeChecked();
  // The stand-in's strip is a small cube at the carrier's own, with no room for a line of its own at each size.
  const names = ["carrier", ...(real ? ["light_strip"] : []), "payload_tube", "sled"];
  // What of the rocket's length is in the view, as the picture of the whole rocket has it.
  const share = async () => {
    const [rocket, window] = [await page.locator(".rw-whole__rocket").boundingBox(), await page.getByTestId("vp.whole-window").boundingBox()];
    return window!.width / rocket!.width;
  };
  /** What of the rocket is under the lower half of the panel, which has what is said in it by now. */
  const under = async () =>
    page.evaluate(({ x, y, width, height }) => {
      const { pickAt } = (window as unknown as { __rwViewport: { pickAt(x: number, y: number): string | null } }).__rwViewport;
      const found = new Set<string>();
      for (let px = x + 2; px < x + width; px += 6) for (let py = y + height / 2; py <= y + height + 2; py += 3) found.add(pickAt(px, Math.min(py, y + height + 2)) ?? "");
      return [...found].filter((id) => id !== "");
    }, (await placement(page).boundingBox())!);
  const apart = async () => {
    const at = await vp<Record<string, [number, number]>>(page, "screenCentres");
    return at["airframe"]![0] - at["payload_tube"]![0];
  };

  for (const [w, h] of [[1536, 1024], [1440, 900], [1280, 800]] as const) {
    await page.setViewportSize({ width: w, height: h });
    await frames(page, 4);
    // Readable in the smallest window as well.
    expect((await page.getByTestId("vp.whole").boundingBox())!.width).toBeGreaterThan(260);
    for (const id of names) await expect(inView(id), `${id} is named at ${w}x${h}`).toHaveCount(1, SLOW);
    await expect(page.getByTestId("vp.mate-label")).toHaveCount(1);
    expect(await under(), `under the panel at ${w}x${h}`).toEqual([]);
    // On the tube the part is in, which is a quarter of the rocket.
    await expect(page.getByTestId("vp.whole-window")).toBeVisible();
    expect(await share(), `the part's surroundings at ${w}x${h}`).toBeLessThan(0.6);

    // Each line ends on the part whose name it has, and turns to the side its name is on.
    const lines = await page.evaluate(() => {
      const { left, top } = document.querySelector('[data-testid="viewport"] canvas')!.getBoundingClientRect();
      const { pickAt } = (window as unknown as { __rwViewport: { pickAt(x: number, y: number): string | null } }).__rwViewport;
      return [...document.querySelectorAll<SVGPolylineElement>("polyline.rw-asm-leader")].map((l) => {
        const [start, elbow, end] = [...l.points].map((p) => ({ x: p.x, y: p.y })) as [DOMPoint, DOMPoint, DOMPoint];
        return { part: l.dataset["part"]!, on: pickAt(left + start.x, top + start.y), folded: (elbow.x - start.x) * (end.x - elbow.x) < -1 };
      });
    });
    expect(lines.map((l) => l.part)).toEqual(expect.arrayContaining(["mate", ...names]));
    for (const l of lines) {
      expect(l.folded, `the line of ${l.part} at ${w}x${h}`).toBe(false);
      if (l.part !== "mate") expect(l.on, `where the line of ${l.part} ends at ${w}x${h}`).toBe(l.part);
    }
    // The button is right beside the name it is for.
    const gap = await page.evaluate(() => {
      const range = document.createRange();
      range.selectNodeContents(document.querySelector('[data-testid="vp.leader-label"][data-part="carrier"]')!);
      const [name, chip] = [range.getBoundingClientRect(), document.querySelector('[data-testid="vp.mention"]')!.getBoundingClientRect()];
      return Math.max(chip.left - name.right, name.left - chip.right);
    });
    expect(gap).toBeGreaterThanOrEqual(0);
    expect(gap).toBeLessThan(10);

    // The balance is there at each size, in the picture of the whole rocket.
    await expect(page.getByTestId("vp.whole-station")).toHaveCount(2);
    // The slider has its name, and its controls are inside its bar.
    await expect(page.getByLabel("Section depth")).toBeVisible();
    const [bar, last] = [await page.getByTestId("section-bar").boundingBox(), await page.getByTestId("section-bar.centre").boundingBox()];
    expect(last!.x + last!.width).toBeLessThanOrEqual(bar!.x + bar!.width);
  }

  // The smallest window has no room for the rocket in small, and the panel still leaves the part in sight.
  await page.setViewportSize({ width: 1024, height: 700 });
  await frames(page, 4);
  await expect(page.getByTestId("vp.whole")).toHaveCount(0);
  expect(await under(), "under the panel at 1024x700").toEqual([]);
  expect(await vp(page, "pointFor", "carrier")).not.toBeNull();
  await page.setViewportSize({ width: 1280, height: 800 });
  await frames(page, 4);

  const near = await apart();
  await page.getByTestId("vp.whole-toggle").click();
  await expect(page.getByTestId("vp.whole-window")).toHaveCount(0);
  await expect.poll(apart).toBeLessThan(near / 2);
  for (const id of ["nose", "fins"]) expect(await vp(page, "pointFor", id)).not.toBeNull();
  // What else fills the rocket has its name when the section shows it; the motor is drawn in its mount.
  for (const [id, name] of [["chute", "Parachute"], ["mount", "Motor"], ["carrier", "Light carrier"]] as const) await expect(inView(id)).toHaveText(name);
  await expect(page.getByTestId("vp.mate-label")).toHaveCount(1);
  await page.getByTestId("vp.whole-toggle").click();
  await expect.poll(apart).toBeCloseTo(near, 0);
});

test("a custom part's row stands in line with its neighbours, and a list that goes on says so", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openCut(page);
  const left = async (id: string, what: string) => (await row(page, id).locator(what).boundingBox())!.x;
  for (const what of [".rw-asm-tree__thumb", ".rw-asm-tree__label"]) {
    const plain = await left("payload_coupler", what);
    for (const id of ["carrier", "light_strip", "sled"]) expect(await left(id, what)).toBeCloseTo(plain, 0);
  }
  const more = page.getByTestId("rail.more");
  await expect(more).toHaveCSS("opacity", "1");
  await page.getByTestId("left-rail").evaluate((el) => el.scrollTo({ top: el.scrollHeight }));
  await expect(more).toHaveCSS("opacity", "0");
  await page.setViewportSize({ width: 1280, height: 1600 });
  await expect(more).toHaveCSS("opacity", "0");
});

test("K26: a sketch, a feature, a parameter and a placement are one step each, undone and redone by the same two buttons", async ({ page }) => {
  test.skip(!(await openPart(page, night.aux, "sled")), "the part's view needs a renderer");
  const undo = page.getByTestId("header.undo");
  const redo = page.getByTestId("header.redo");
  const features = page.getByTestId("parts.feature");
  const length = page.locator('[data-testid="parts.param"][data-param="sled_length"]').getByTestId("parts.param.value");
  const plate = features.filter({ has: page.getByText("Extrude plate", { exact: true }) });
  const count = await features.count();
  const at = async () => ({ features: await features.count(), plate: await plate.count(), length: await length.inputValue(), offset: written("carrier")!.attach!["offset"] ?? null });
  const seen = [await at()];
  const targets = [await undo.getAttribute("data-target")];
  const done = async (change: Partial<(typeof seen)[number]>): Promise<void> => {
    const now = { ...seen.at(-1)!, ...change };
    await expect.poll(at, SLOW).toEqual(now);
    // One more step to go back to, and nothing ahead.
    await expect.poll(() => undo.getAttribute("data-target"), SLOW).not.toBe(targets.at(-1));
    await expect(redo).toBeDisabled();
    seen.push(now);
    targets.push(await undo.getAttribute("data-target"));
  };

  await page.keyboard.press("Shift+S");
  await page.getByTestId("sketch.planes.item").first().click();
  await expect(page.getByTestId("sketch")).toBeVisible(SLOW);
  await page.keyboard.press("c");
  const view = (await page.getByTestId("parts.view").locator("canvas").boundingBox())!;
  for (const [x, y] of [[0.5, 0.6], [0.55, 0.6]] as const) await page.mouse.click(view.x + x * view.width, view.y + y * view.height);
  await expect(page.locator('[data-testid="sketch.curve"][data-kind="circle"]')).toHaveCount(1);
  await expect(page.getByTestId("sketch")).not.toHaveAttribute("data-asking", /./, SLOW);
  // What is drawn on the way is not a step of the project's; the whole of it is one.
  expect(await at()).toEqual(seen[0]);
  await page.getByTestId("sketch.confirm").click();
  await done({ features: count + 1 });

  await plate.click();
  await page.keyboard.press("F2");
  await page.getByTestId("parts.feature.name").fill("Base plate");
  await page.keyboard.press("Enter");
  await done({ plate: 0 });

  const was = await length.inputValue();
  await length.fill("140");
  await length.press("Enter");
  expect(was).toBe("150");
  await done({ length: "140" });

  await page.getByRole("tab", { name: "Assembly", exact: true }).click();
  await openPlacement(page, "carrier");
  await page.getByTestId("placement.x").fill("6");
  await page.getByTestId("placement.x").press("Enter");
  await page.getByTestId("placement.accept").click();
  await expect(placement(page)).toHaveCount(0, SLOW);
  await page.getByRole("tab", { name: "Parts", exact: true }).click();
  await clickPart(page, "sled");
  await done({ offset: "6 mm" });

  for (let i = seen.length - 2; i >= 0; i--) {
    await expect(undo).toBeEnabled(SLOW);
    await undo.click();
    await expect.poll(at, SLOW).toEqual(seen[i]);
  }
  for (let i = 1; i < seen.length; i++) {
    await expect(redo).toBeEnabled(SLOW);
    await redo.click();
    await expect.poll(at, SLOW).toEqual(seen[i]);
  }
  await expect(redo).toBeDisabled();
});
