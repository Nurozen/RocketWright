/**
 * `s-assembly-night` (mockup 06): the night-launch rocket on Design's Assembly
 * tab in the Night look, whole and seen as the tab opens, lit by its own strips.
 */
import { requireEmbed, settle, treePictures, waitFor, type DriveContext } from "../hooks.ts";

export interface NightState {
  tab: string;
  view: string;
  section: boolean;
  look: string;
  /** The switch's choices, and the one that is on. */
  choices: string[];
  chosen: string;
  brightness: string;
  note: string;
  /** Lights of the rocket that are on. */
  lamps: number;
  notDrawn: string;
  /** The names drawn beside the parts: none, until one is selected or pointed at. */
  labels: string[];
  /** The part panel is open, with nothing to say of a part. */
  panel: boolean;
  /** Between the rocket and the nearest edge of the view (px). */
  room: number;
}

/** The page as a person reads it; plain data. */
export function readNight(): NightState {
  const el = (id: string) => document.querySelector<HTMLElement>(`[data-testid="${id}"]`);
  const view = el("viewport");
  const choices = [...document.querySelectorAll<HTMLElement>('[data-testid="look"] [role="radio"]')];
  const probe = (window as unknown as { __rwViewport?: { look(): { lamps: number }; room(): number } }).__rwViewport;
  return {
    tab: document.querySelector('.rw-local-tabs [role="tab"][aria-selected="true"]')?.textContent?.trim() ?? "",
    view: view?.dataset["view"] ?? "",
    section: view?.dataset["section"] === "true",
    look: view?.dataset["look"] ?? "",
    choices: choices.map((c) => c.textContent?.trim() ?? ""),
    chosen: choices.find((c) => c.getAttribute("aria-checked") === "true")?.textContent?.trim() ?? "",
    brightness: el("brightness-bar.value")?.getAttribute("aria-valuetext") ?? "",
    note: el("brightness-bar.note")?.textContent?.trim() ?? "",
    lamps: probe?.look().lamps ?? 0,
    notDrawn: [view?.dataset["notDrawn"], view?.dataset["standIns"]].filter((x) => x !== undefined && x !== "").join(","),
    labels: [...document.querySelectorAll('[data-testid="vp.leader-label"]')].map((l) => l.textContent?.trim() ?? ""),
    panel: el("inspector") !== null,
    room: Math.round(probe?.room() ?? -1),
  };
}

/** Throws unless the page is what the surface describes: four strips, each with its light on. */
export function requireNight(s: NightState): void {
  if (s.tab !== "Assembly") throw new Error(`capture: the open tab is ${s.tab || "none"}, not Assembly`);
  if (s.section || s.view !== "iso") throw new Error(`capture: the rocket is ${s.section ? "cut" : "whole"} and seen from ${s.view || "nowhere"}, not whole and as the tab opens`);
  if (s.choices.join() !== "Studio,Night" || s.chosen !== "Night" || s.look !== "night") throw new Error(`capture: the look is ${s.look || "none"} and the switch has ${s.chosen || "nothing"} on of ${s.choices.join(", ") || "none"}`);
  if (s.notDrawn !== "") throw new Error(`capture: not every custom part is drawn: ${s.notDrawn}`);
  if (s.lamps !== 4) throw new Error(`capture: ${s.lamps} of the rocket's lights are on, not the four strips`);
  if (s.labels.length > 0) throw new Error(`capture: the view names ${s.labels.join(", ")}, with nothing selected`);
  if (s.panel) throw new Error("capture: the part panel is over the rocket, with nothing selected");
  if (s.room < 8) throw new Error(`capture: the rocket is ${s.room} px from the edge of the view, not whole in it`);
  if (s.brightness === "" || !/not a brightness calculation/.test(s.note)) throw new Error(`capture: the brightness is "${s.brightness}" and its note "${s.note}"`);
}

function clickNight(): boolean {
  const el = document.querySelector<HTMLElement>('[data-testid="look.night"]');
  el?.click();
  return el !== null;
}

/** Switches the drawn rocket to Night, and waits until its lights are on. */
export async function switchToNight({ page }: DriveContext): Promise<NightState> {
  await waitFor(page, "the rocket drawn, its custom parts too", () => {
    const v = document.querySelector<HTMLElement>('[data-testid="viewport"]');
    return v?.dataset["ready"] === "true" && (v.dataset["notDrawn"] ?? "") === "" && (v.dataset["standIns"] ?? "") === "";
  }, null, { timeoutMs: 120_000, diag: readNight });
  if (!(await page.evaluate(clickNight, null))) throw new Error("capture: the view has no switch to Night");
  // Without a graphics card the first frame of the look takes its time.
  await waitFor(page, "the rocket's lights", () => ((window as unknown as { __rwViewport?: { look(): { lamps: number } } }).__rwViewport?.look().lamps ?? 0) > 0, null, { timeoutMs: 120_000, diag: readNight });
  // The status line is at rest, as on the other surface of this tab.
  await waitFor(page, "the design check's word on the shapes", () => ["good", "bad"].includes(document.querySelector<HTMLElement>('[data-testid="assembly.interference"]')?.dataset["tone"] ?? ""), null, { timeoutMs: 120_000, diag: readNight });
  await treePictures(page);
  await settle(page, 1500);
  return page.evaluate(readNight, null);
}

export default async function drive(ctx: DriveContext): Promise<unknown> {
  await requireEmbed(ctx.page);
  const unready = (await ctx.paneReady?.()) ?? null;
  if (unready !== null) throw new Error(`capture: ${unready}`);
  const state = await switchToNight(ctx);
  requireNight(state);
  return state;
}
