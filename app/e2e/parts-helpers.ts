/**
 * What the Parts page's specs share: the night-launch rocket with its two
 * custom parts on a server of its own, the page opened on one of them, and
 * the page's own answer to where things are (`window.__rwParts`), so a spec
 * points at a face by its words as a person does.
 *
 * The parts are built by the CAD worker `RW_CAD_WORKER` names, else by the
 * tests' stand-in, whose parts are plain blocks and whose meshes name things
 * its measurements do not know: `real` tells a spec which it has.
 */
import { expect, type Page } from "@playwright/test";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { makeProject } from "../../scripts/fixtures/night-launch-parts.ts";
import { auxProject, REPO, type AuxProject } from "./aux-project.ts";
import { SCRATCH } from "./live.ts";
import { viewport, vp, WEB } from "./viewport-helpers.ts";

export const real = (process.env["RW_CAD_WORKER"] ?? "") !== "";

export interface NightLaunch {
  aux: AuxProject;
  stop(): Promise<void>;
}

/** `place`: arguments of `rw part place`, one component each, put in before the app opens the project. */
export async function nightLaunch(place: readonly (readonly string[])[] = []): Promise<NightLaunch> {
  const worker = process.env["RW_CAD_WORKER"] || join(dirname(process.env["RW_SIDECAR_BIN"] ?? join(REPO, "target/rw-doubles/rocketwright")), "rw-cad-worker-stand-in");
  if (!existsSync(worker)) throw new Error(`no CAD worker at ${worker}: run \`make bin-doubles\`, or set RW_CAD_WORKER`);
  const src = join(mkdtempSync(join(SCRATCH, "rw-e2e-parts-")), "Night launch");
  makeProject(src);
  for (const args of place) {
    const put = spawnSync(process.env["RW_SIDECAR_BIN"] ?? join(REPO, "target/rw-doubles/rocketwright"), ["-C", src, "part", "place", ...args], { env: { ...process.env, RW_CAD_WORKER: worker }, encoding: "utf8" });
    // 1: it is in the rocket, and the check has something to say about it: that it is not built yet.
    if (put.status !== 0 && put.status !== 1) throw new Error(`part place ${args.join(" ")}: ${put.stdout}${put.stderr}`);
  }
  const aux = await auxProject(src, "Night launch", { RW_CAD_WORKER: worker });
  return {
    aux,
    async stop() {
      await aux.stop();
      rmSync(dirname(src), { recursive: true, force: true });
    },
  };
}

/** Opens the Parts tab on `part` and waits for its shape. False where nothing can be drawn. */
export async function openPart(page: Page, aux: AuxProject, part: string): Promise<boolean> {
  await page.goto(`${WEB}?rpc=${encodeURIComponent(aux.rpc)}&http=${encodeURIComponent(aux.http)}&page=01`);
  await expect(viewport(page)).toHaveAttribute("data-ready", "true", { timeout: 60_000 });
  await page.getByRole("button", { name: "Settings" }).first().click();
  await page.getByText("Show the Parts tab").click();
  await page.keyboard.press("Escape");
  if ((await vp<string>(page, "backend")) === "none") return false;
  await page.getByRole("tab", { name: "Parts", exact: true }).click();
  await page.locator(`[data-testid="parts.tab"][data-part="${part}"]`).click();
  await shaped(page, part);
  return true;
}

export async function shaped(page: Page, part: string): Promise<void> {
  const view = page.getByTestId("parts.view");
  await expect(view).toHaveAttribute("data-part", part);
  await expect(view).toHaveAttribute("data-state", "ready", { timeout: 90_000 });
}

export interface Thing {
  kind: string;
  key: string;
  name: string;
  words: string;
  at: { x: number; y: number } | null;
}

export async function things(page: Page, kind: "face" | "edge" | "vertex" | "body"): Promise<Thing[]> {
  return page.evaluate((k) => (window as unknown as { __rwParts: { topo(kind: string): Thing[] } }).__rwParts.topo(k), kind) as Promise<Thing[]>;
}

/** One that can be pointed at, by its words. */
export async function inSight(page: Page, kind: "face" | "edge" | "vertex" | "body", words: RegExp = /./): Promise<Thing & { at: { x: number; y: number } }> {
  const all = await things(page, kind);
  const found = all.find((t) => t.at !== null && words.test(t.words));
  if (found === undefined) throw new Error(`no ${kind} in sight is called ${String(words)}: ${all.map((t) => `${t.words}${t.at === null ? " (hidden)" : ""}`).join("; ")}`);
  return found as Thing & { at: { x: number; y: number } };
}
