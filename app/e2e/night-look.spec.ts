/**
 * The Night look in the browser: the rocket is lit by its own parts, the
 * brightness scales their light in the picture, and the studio comes back as it
 * was with nothing written. The stand-in CAD worker's blocks light nothing, so
 * those tests need `RW_CAD_WORKER`; without it there is no look to choose.
 *
 * Orbiting is held to its frame rates (30 a second at Night, 45 in the studio)
 * on a graphics card only.
 */
import { expect, test, type Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { decodePng, type Image } from "./bar/png.ts";
import { real, seededProject, type NightLaunch } from "./parts-helpers.ts";
import { frames, row, saveArtifact, viewport, vp, WEB } from "./viewport-helpers.ts";

let night: NightLaunch;
/** Frames the graphics card refused: the view then stays at the last one it drew. */
let refused: string[] = [];
test.use({ viewport: { width: 1280, height: 800 } });
test.beforeEach(async ({ page }) => {
  // Without a graphics card each look has its shaders made by the processor.
  test.setTimeout(600_000);
  night = await seededProject("s-assembly-night");
  refused = [];
  page.on("console", (m) => void (/WebGPURenderer|WebGLRenderer|GPUValidationError/.test(m.text()) && m.type() === "error" && refused.push(m.text().slice(0, 300))));
  await page.goto(`${WEB}?rpc=${encodeURIComponent(night.aux.rpc)}&http=${encodeURIComponent(night.aux.http)}&page=01`);
  await expect(viewport(page)).toHaveAttribute("data-ready", "true", { timeout: 90_000 });
  await expect(viewport(page)).not.toHaveAttribute("data-not-drawn", /./, { timeout: 90_000 });
});
test.afterEach(async () => night?.stop());

const written = () => readFileSync(join(night.aux.dir, "rocket.rw.toml"), "utf8");
const slider = (page: Page) => page.getByTestId("brightness-bar.value");

/** The view as drawn, once two pictures in a row are the same. */
async function picture(page: Page, name: string): Promise<Image> {
  let last = "";
  for (let i = 0; i < 12; i++) {
    await frames(page, 2);
    const { png_base64: png } = await vp<{ png_base64: string }>(page, "captureFresh");
    if (png === last) break;
    last = png;
  }
  saveArtifact("night", `${name}.png`, last);
  return decodePng(Buffer.from(last, "base64"));
}

const light = (img: Image, x: number, y: number): number => {
  const i = (Math.min(img.height - 1, Math.max(0, Math.round(y))) * img.width + Math.min(img.width - 1, Math.max(0, Math.round(x)))) * (img.data.length / (img.width * img.height));
  return 0.2126 * img.data[i]! + 0.7152 * img.data[i + 1]! + 0.0722 * img.data[i + 2]!;
};
function mean(img: Image, x0 = 0, y0 = 0, x1 = img.width, y1 = img.height): number {
  let sum = 0;
  let n = 0;
  for (let y = y0; y < y1; y += 2) for (let x = x0; x < x1; x += 2, n++) sum += light(img, x, y);
  return sum / n;
}

test("a rocket with nothing lit in it has no Night look", async ({ page }) => {
  test.skip(real, "its strips are lit");
  await expect(page.getByTestId("look")).toHaveCount(0);
});

test("Night lights the rocket by its own parts, and the studio comes back as it was", async ({ page }) => {
  test.skip(!real, "the stand-in's parts light nothing");
  await expect(page.getByTestId("look.studio")).toHaveAttribute("aria-checked", "true");
  const before = written();
  const steps = await page.getByTestId("history.step").count();
  const drawn = (await vp<string>(page, "backend")) !== "none";
  const studio = drawn ? await picture(page, "studio") : null;

  await page.getByTestId("look.night").click();
  await expect(viewport(page)).toHaveAttribute("data-look", "night");
  await expect(page.getByTestId("brightness-bar.note")).toHaveText("A picture, not a brightness calculation");
  await expect(slider(page)).toHaveValue("70");
  if (drawn) {
    // One light a strip.
    await expect.poll(async () => (await vp<{ lamps: number }>(page, "look")).lamps, { timeout: 120_000 }).toBe(4);
    const lit = await picture(page, "night");
    expect(mean(lit)).toBeLessThan(mean(studio!));
    // The far corner is dark, and the strips are not.
    const tube = (await vp<Record<string, [number, number]>>(page, "screenCentres"))["light_strip"]!;
    const by = (img: Image, r = 14) => mean(img, Math.round(tube[0]) - r, Math.round(tube[1]) - r, Math.round(tube[0]) + r, Math.round(tube[1]) + r);
    expect(mean(lit, 0, lit.height - 60, 60, lit.height)).toBeLessThan(20);
    expect(by(lit)).toBeGreaterThan(60);

    await slider(page).fill("0");
    await expect(page.getByTestId("brightness-bar")).toContainText("0%");
    await expect.poll(async () => (await vp<{ lamps: number }>(page, "look")).lamps).toBe(0);
    const out = await picture(page, "night-out");
    expect(by(out)).toBeLessThan(0.7 * by(lit));
    await slider(page).fill("100");
    expect(by(await picture(page, "night-full"))).toBeGreaterThan(by(lit));

    // A hidden strip takes its light with it.
    await row(page, "light_strip").getByTestId("tree.eye").click();
    expect(by(await picture(page, "night-hidden"))).toBeLessThan(0.7 * by(lit));
    await row(page, "light_strip").getByTestId("tree.eye").click();
  }

  await page.getByTestId("look.studio").click();
  await expect(viewport(page)).toHaveAttribute("data-look", "studio");
  await expect(page.getByTestId("brightness-bar")).toHaveCount(0);
  if (drawn) {
    const again = await picture(page, "studio-again");
    expect(Buffer.from(again.data).equals(Buffer.from(studio!.data)), "the studio's picture").toBe(true);
  }
  expect(refused).toEqual([]);
  // Neither the look nor the brightness is the rocket's.
  expect(written()).toBe(before);
  await expect(page.getByTestId("history.step")).toHaveCount(steps);
});

type XY = [number, number];
interface Leader {
  part: string;
  line: [XY, XY, XY];
}
const LEADERS = "polyline.rw-asm-leader";
const leaders = (page: Page): Promise<Leader[]> =>
  page.locator(LEADERS).evaluateAll((all) => all.map((l) => ({ part: (l as SVGElement).dataset["part"] ?? "", line: l.getAttribute("points")!.split(" ").map((p) => p.split(",").map(Number)) as [XY, XY, XY] })));
function crossing(a: Leader, b: Leader): boolean {
  const side = (p: XY, q: XY, r: XY) => Math.sign((q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]));
  const cut = (p: XY, q: XY, r: XY, s: XY) => side(p, q, r) !== side(p, q, s) && side(r, s, p) !== side(r, s, q);
  return [0, 1].some((i) => [0, 1].some((j) => cut(a.line[i]!, a.line[i + 1]!, b.line[j]!, b.line[j + 1]!)));
}
/** The leaders are apart, and each ends on the part it names: a click there would select it, or what it is seen through. */
async function expectTrue(page: Page, through: string): Promise<void> {
  const all = await leaders(page);
  const at = await vp<Record<string, XY>>(page, "screenCentres");
  const box = (await page.getByTestId("viewport-canvas").boundingBox())!;
  for (const [i, a] of all.entries()) {
    for (const b of all.slice(i + 1)) expect(crossing(a, b), `${a.part} and ${b.part}`).toBe(false);
    const [from, to] = [a.line[0], at[a.part]!];
    const k = Math.min(1, 3 / Math.max(Math.hypot(to[0] - from[0], to[1] - from[1]), 1e-6));
    // On the part itself, or on its outline with the part just inside.
    const hit = (f: number) => vp<string | null>(page, "pickAt", box.x + from[0] + (to[0] - from[0]) * f, box.y + from[1] + (to[1] - from[1]) * f);
    if ((await hit(0)) !== a.part) expect([a.part, through, null], `where the name of ${a.part} points`).toContain(await hit(k));
  }
}
/** Where a part (first the clear tube, on both its sides) meets the next, seen in the middle of the body, and the way from there along that next one. */
async function besideTube(page: Page): Promise<{ edge: XY; way: XY }[]> {
  const at = await vp<Record<string, XY>>(page, "screenCentres");
  const box = (await page.getByTestId("viewport-canvas").boundingBox())!;
  const out: { edge: XY; way: XY }[] = [];
  for (const [part, id] of [["payload_tube", "nose"], ["payload_tube", "electronics_bay"], ["electronics_bay", "airframe"]] as const) {
    const [tube, to] = [at[part]!, at[id]!];
    const far = Math.hypot(to[0] - tube[0], to[1] - tube[1]);
    const way: XY = [(to[0] - tube[0]) / far, (to[1] - tube[1]) / far];
    let d = 0;
    while (d < far && (await vp<string | null>(page, "pickAt", box.x + tube[0] + way[0] * d, box.y + tube[1] + way[1] * d)) !== id) d++;
    out.push({ edge: [tube[0] + way[0] * d, tube[1] + way[1] * d], way });
  }
  return out;
}
/** The mean colour of a patch of the picture. */
function colour(img: Image, [x, y]: XY, r = 5): { r: number; g: number; b: number } {
  const n = img.data.length / (img.width * img.height);
  const sum = [0, 0, 0];
  for (let j = -r; j <= r; j++) for (let i = -r; i <= r; i++) for (let c = 0; c < 3; c++) sum[c]! += img.data[((Math.round(y) + j) * img.width + Math.round(x) + i) * n + c]!;
  const [red, green, blue] = sum.map((v) => v / (2 * r + 1) ** 2);
  return { r: red!, g: green!, b: blue! };
}

test("the strips light what is next to them, warm and fading", async ({ page }) => {
  test.skip(!real, "the stand-in's parts light nothing");
  test.skip((await vp<string>(page, "backend")) === "none", "nothing is drawn");
  await page.getByTestId("look.night").click();
  await expect.poll(async () => (await vp<{ lamps: number }>(page, "look")).lamps, { timeout: 120_000 }).toBe(4);
  const [a, b, seam] = await besideTube(page);
  const length = Math.hypot(b!.edge[0] - a!.edge[0], b!.edge[1] - a!.edge[1]);
  const lit = await picture(page, "night-spill");
  const level = ({ r, g, b }: { r: number; g: number; b: number }) => 0.2126 * r + 0.7152 * g + 0.0722 * b;
  // Forward on the nose and aft on the bay, from beside the tube to half its length away.
  for (const { edge, way } of [a!, b!]) {
    const patches = [0.06, 0.22, 0.45].map((d) => colour(lit, [edge[0] + way[0] * d * length, edge[1] + way[1] * d * length], 4));
    const levels = patches.map(level);
    expect(levels[0], `${levels}`).toBeGreaterThan(1.25 * levels[2]!);
    expect(levels[1], `${levels}`).toBeGreaterThan(levels[2]!);
    // Lit, and not only tinted, at the rim; most of that is gone half a tube on.
    expect(levels[0], `${levels}`).toBeGreaterThan(130);
    expect(levels[0], `${levels}`).toBeGreaterThan(1.5 * levels[2]!);
    expect(patches[0]!.r, JSON.stringify(patches[0])).toBeGreaterThan(1.05 * patches[0]!.b);
    console.log(`the light along the body: ${levels.map((l) => l.toFixed(0)).join(", ")}, ${(patches[0]!.r / patches[0]!.b).toFixed(2)} red over blue`);
  }
  // The white airframe behind the grey bay is further from the light, and no lighter than it.
  const [bay, airframe] = [-10, 10].map((d) => level(colour(lit, [seam!.edge[0] + seam!.way[0] * d, seam!.edge[1] + seam!.way[1] * d], 3)));
  expect(airframe! / bay!, `${bay} and ${airframe} at the seam`).toBeLessThan(1.06);
  // A pool on the floor under the tube, on a ground that is there without it and has no colour of its own.
  const tube = (await vp<Record<string, XY>>(page, "screenCentres"))["payload_tube"]!;
  const down: XY = b!.way[0] > 0 ? [-b!.way[1], b!.way[0]] : [b!.way[1], -b!.way[0]];
  const floor = (d: number) => colour(lit, [tube[0] + down[0] * d * length, tube[1] + down[1] * d * length], 4);
  const [pool, edge] = [floor(0.45), floor(1.1)];
  const ground = colour(lit, [lit.width * 0.75, lit.height * 0.45], 8);
  console.log(`the floor: pool ${JSON.stringify(pool)}, its edge ${JSON.stringify(edge)}, ground ${JSON.stringify(ground)}; the seam ${bay}, ${airframe}`);
  expect(pool.r).toBeGreaterThan(1.8 * pool.b);
  expect(level(pool)).toBeGreaterThan(2 * level(edge));
  expect(level(ground)).toBeGreaterThan(8);
  expect(level(ground)).toBeLessThan(45);
  expect(Math.max(ground.r, ground.g, ground.b) - Math.min(ground.r, ground.g, ground.b)).toBeLessThan(6);
});

test("all of the rocket is in the view at Night, where the studio had it, at every size", async ({ page }) => {
  test.skip(!real, "the stand-in's parts light nothing");
  for (const [width, height] of [[1536, 1024], [1440, 900], [1280, 800]] as const) {
    await page.setViewportSize({ width, height });
    await frames(page, 4);
    const studio = JSON.stringify(await vp(page, "screenCentres"));
    await page.getByTestId("look.night").click();
    await expect(viewport(page)).toHaveAttribute("data-look", "night");
    await frames(page, 4);
    expect(await vp<number>(page, "room"), `at ${width}x${height}`).toBeGreaterThanOrEqual(8);
    expect(JSON.stringify(await vp(page, "screenCentres"))).toBe(studio);
    // The tail is seen, and not only somewhere behind the rest.
    for (const id of ["nose", "fins", "airframe"]) expect(await vp(page, "pointFor", id), id).not.toBeNull();
    await page.getByTestId("look.studio").click();
    await expect(viewport(page)).toHaveAttribute("data-look", "studio");
  }
});

test("a view the person has turned stays theirs when Night goes on and off", async ({ page }) => {
  test.skip(!real, "the stand-in's parts light nothing");
  const box = (await viewport(page).boundingBox())!;
  await page.mouse.move(box.x + 60, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(box.x + 160, box.y + box.height / 2 + 30, { steps: 5 });
  await page.mouse.up();
  // The turn runs out by itself.
  let last = "";
  await expect.poll(async () => { const was = last; last = JSON.stringify(await vp(page, "screenCentres")); return last === was; }).toBe(true);
  const drawn = (await vp<string>(page, "backend")) !== "none";
  const studio = drawn ? mean(await picture(page, "turned-studio")) : 0;
  for (const look of ["night", "studio"]) {
    await page.getByTestId(`look.${look}`).click();
    await expect(viewport(page)).toHaveAttribute("data-look", look);
    await frames(page, 4);
    if (drawn && look === "night") {
      await expect.poll(async () => (await vp<{ lamps: number }>(page, "look")).lamps, { timeout: 120_000 }).toBe(4);
      // The same view in both looks: Night is dark.
      expect(mean(await picture(page, "turned-night"))).toBeLessThan(0.6 * studio);
    }
    expect(JSON.stringify(await vp(page, "screenCentres")), look).toBe(last);
  }
});

test("the names are true in both looks, and at Night there is one only for the part that is meant", async ({ page }) => {
  test.skip(!real, "the stand-in's parts light nothing");
  const name = page.getByTestId("vp.leader-label");
  await expect.poll(() => name.count()).toBeGreaterThan(3);
  await expectTrue(page, "payload_tube");
  await expect(page.getByTestId("inspector")).toBeVisible();

  await page.getByTestId("look.night").click();
  await expect(viewport(page)).toHaveAttribute("data-look", "night");
  await expect(name).toHaveCount(0);
  // Nothing is selected: the panel is gone, and the switch has its corner.
  await expect(page.getByTestId("inspector")).toHaveCount(0);
  const [view, sw] = [(await viewport(page).boundingBox())!, (await page.getByTestId("look").boundingBox())!];
  expect(view.x + view.width - (sw.x + sw.width)).toBeLessThan(30);

  const bay = (await vp<{ x: number; y: number } | null>(page, "pointFor", "electronics_bay"))!;
  await page.mouse.move(bay.x, bay.y);
  await expect(name).toHaveCount(1);
  await expect(name).toHaveAttribute("data-part", "electronics_bay");
  await page.mouse.move(view.x + 40, view.y + view.height / 2);
  await expect(name).toHaveCount(0);

  await row(page, "nose").click();
  await expect(name).toHaveCount(1);
  await expect(name).toHaveAttribute("data-part", "nose");
  await expectTrue(page, "payload_tube");
  await expect(page.getByTestId("inspector")).toBeVisible();
  // The switch is beside the panel, not under it.
  const [panel, beside] = [(await page.getByTestId("inspector").boundingBox())!, (await page.getByTestId("look").boundingBox())!];
  expect(beside.x + beside.width).toBeLessThanOrEqual(panel.x);
  await page.getByTestId("look.studio").click();
  await expect.poll(() => name.count()).toBeGreaterThan(3);
});

test("every part in the tree has its picture", async ({ page }) => {
  const status = page.getByTestId("thumbs.status");
  await expect(status).toHaveAttribute("data-state", /ready|unavailable/, { timeout: 240_000 });
  test.skip((await status.getAttribute("data-state")) === "unavailable", "nothing is drawn");
  await expect(page.getByTestId("rail.nav-row").locator('[data-source="icon"]')).toHaveCount(0);
});

/** Frames the page draws in a second while the pointer turns the rocket. */
async function orbit(page: Page): Promise<number> {
  const box = (await viewport(page).boundingBox())!;
  // On the backdrop: the drag must not start on a control.
  const at = { x: box.x + 60, y: box.y + box.height / 2 };
  await page.mouse.move(at.x, at.y);
  await page.mouse.down();
  const counted = page.evaluate(async () => {
    const seen = new Set<string>();
    const dir = () => (window as unknown as { __rwViewport: { cameraDir(): number[] } }).__rwViewport.cameraDir().join();
    const t0 = performance.now();
    while (performance.now() - t0 < 3000) {
      await new Promise((r) => requestAnimationFrame(r));
      seen.add(dir());
    }
    return (seen.size - 1) / ((performance.now() - t0) / 1000);
  });
  const until = Date.now() + 3200;
  for (let i = 0; Date.now() < until; i++) await page.mouse.move(at.x + 120 * Math.sin(i / 60), at.y + 20 * Math.sin(i / 45));
  await page.mouse.up();
  return counted;
}

test("R11.4: the rocket turns at 30 frames a second at Night and 45 in the studio", async ({ page }) => {
  test.skip(!real, "the stand-in's parts light nothing");
  test.skip((await vp<string>(page, "backend")) === "none", "nothing is drawn");
  const card = await page.evaluate(async () => {
    type Adapter = { isFallbackAdapter?: boolean; info?: { vendor?: string; architecture?: string } } | null;
    const a = (await (navigator as unknown as { gpu?: { requestAdapter(): Promise<Adapter> } }).gpu?.requestAdapter()) ?? null;
    const g = document.createElement("canvas").getContext("webgl2");
    const names = g?.getExtension("WEBGL_debug_renderer_info");
    return [a?.info?.vendor, a?.info?.architecture, names ? String(g!.getParameter(names.UNMASKED_RENDERER_WEBGL)) : ""].filter(Boolean).join(" ");
  });
  test.skip(card === "" || /swiftshader|llvmpipe|software/i.test(card), "no graphics card to hold to the frame rates");
  // Warmed up first: a look's first frames make its shaders.
  await orbit(page);
  const studio = await orbit(page);
  await page.getByTestId("look.night").click();
  await expect.poll(async () => (await vp<{ lamps: number }>(page, "look")).lamps, { timeout: 120_000 }).toBeGreaterThan(0);
  await orbit(page);
  const atNight = await orbit(page);
  console.log(`orbit on ${await vp<string>(page, "backend")}, ${card}: studio ${studio.toFixed(1)}, night ${atNight.toFixed(1)} frames a second`);
  expect(studio).toBeGreaterThanOrEqual(45);
  expect(atNight).toBeGreaterThanOrEqual(30);
});
