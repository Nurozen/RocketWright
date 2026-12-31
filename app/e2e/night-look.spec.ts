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
    expect(mean(lit)).toBeLessThan(0.6 * mean(studio!));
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
