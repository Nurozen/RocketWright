/**
 * `s-assembly-custom` (mockup 04): the night-launch rocket on Design's
 * Assembly tab, cut lengthwise and seen from the side, with the light carrier
 * selected and its Placement panel open over the view.
 */
import { requireEmbed, settle, treePictures, waitFor, type DriveContext } from "../hooks.ts";

export interface PlacedState {
  tab: string;
  view: string;
  section: boolean;
  selected: string;
  row: string;
  /** Rows with the Custom mark, and those of them that are built. */
  custom: string[];
  built: string[];
  notDrawn: string;
  panel: { part: string; on: string; offset: string; rotation: string; fit: string; interference: string; accept: boolean; cancel: boolean } | null;
  status: { interference: string; tone: string; mass: string; cg: string; stability: string } | null;
}

/** The page as a person reads it; plain data. */
export function readPlaced(): PlacedState {
  const el = (id: string) => document.querySelector<HTMLElement>(`[data-testid="${id}"]`);
  const text = (id: string) => el(id)?.textContent?.trim() ?? "";
  const value = (id: string) => document.querySelector<HTMLInputElement>(`input[data-testid="${id}"]`)?.value ?? "";
  const view = el("viewport");
  const marked = [...document.querySelectorAll<HTMLElement>('[data-testid="rail.nav-row"]')].flatMap((r) => {
    const mark = r.querySelector<HTMLElement>('[data-testid="tree.custom"]');
    return mark === null ? [] : [{ id: r.dataset["part"] ?? "", build: mark.dataset["build"] ?? "" }];
  });
  return {
    tab: document.querySelector('.rw-local-tabs [role="tab"][aria-selected="true"]')?.textContent?.trim() ?? "",
    view: view?.dataset["view"] ?? "",
    section: view?.dataset["section"] === "true",
    selected: view?.dataset["selected"] ?? "",
    row: document.querySelector<HTMLElement>('[data-testid="rail.nav-row"][aria-selected="true"]')?.dataset["part"] ?? "",
    custom: marked.map((m) => m.id),
    built: marked.filter((m) => m.build === "built").map((m) => m.id),
    notDrawn: [view?.dataset["notDrawn"], view?.dataset["standIns"]].filter((x) => x !== undefined && x !== "").join(","),
    panel:
      el("placement") === null
        ? null
        : {
            part: el("placement")!.dataset["part"] ?? "",
            on: text("placement.on"),
            offset: value("placement.x"),
            rotation: value("placement.rotation"),
            fit: text("placement.fit"),
            interference: text("placement.interference"),
            accept: el("placement.accept") !== null,
            cancel: el("placement.cancel") !== null,
          },
    status: el("assembly.status") === null ? null : { interference: text("assembly.interference"), tone: el("assembly.interference")?.dataset["tone"] ?? "", mass: text("assembly.mass"), cg: text("assembly.cg"), stability: text("assembly.stability") },
  };
}

/** Throws unless the page is what the surface describes. */
export function requirePlaced(s: PlacedState, part: string, custom: readonly string[]): void {
  if (s.tab !== "Assembly") throw new Error(`capture: the open tab is ${s.tab || "none"}, not Assembly`);
  if (!s.section || s.view !== "side") throw new Error(`capture: the rocket is ${s.section ? "cut" : "not cut"} and seen from ${s.view || "nowhere"}, not cut and from the side`);
  if (s.selected !== part || s.row !== part) throw new Error(`capture: ${s.selected || "nothing"} is selected in the view and ${s.row || "nothing"} in the tree, not ${part}`);
  if (custom.some((id) => !s.custom.includes(id))) throw new Error(`capture: marked Custom are ${s.custom.join(", ") || "none"}, not ${custom.join(", ")}`);
  if (custom.some((id) => !s.built.includes(id)) || s.notDrawn !== "") throw new Error(`capture: not every custom part is built and drawn: ${custom.filter((id) => !s.built.includes(id)).join(", ") || s.notDrawn}`);
  const p = s.panel;
  if (p === null || p.part !== part) throw new Error(`capture: the Placement panel is ${p === null ? "closed" : `on ${p.part}`}, not on ${part}`);
  if (p.on === "" || p.offset === "" || p.rotation === "" || !p.accept || !p.cancel) throw new Error(`capture: the Placement panel says on "${p.on}", offset "${p.offset}", rotation "${p.rotation}"${p.accept && p.cancel ? "" : ", and has no tick or no cross"}`);
  const st = s.status;
  if (st === null || st.mass === "" || st.cg === "" || st.stability === "") throw new Error("capture: the status line does not give the mass, the centre of gravity and the stability");
  if (st.tone !== "good" && st.tone !== "bad") throw new Error(`capture: the status line has no result of the interference check: ${st.interference || "nothing"}`);
}

function clickOn(selector: string): boolean {
  const el = document.querySelector<HTMLElement>(selector);
  el?.click();
  return el !== null;
}

async function press({ page }: DriveContext, what: string, selector: string): Promise<void> {
  if (!(await page.evaluate(clickOn, selector))) throw new Error(`capture: there is no ${what}`);
}

function pickView(name: string): boolean {
  const chip = [...document.querySelectorAll<HTMLElement>('[data-testid="toolbar.view-chip"]')].find((c) => c.textContent?.trim() === name);
  chip?.click();
  return chip !== undefined;
}

/** Cuts the rocket, turns it side on, and opens the placement of `part`. */
export async function openPlacementOf(ctx: DriveContext, part: string): Promise<PlacedState> {
  const { page } = ctx;
  await waitFor(page, "the rocket drawn, its custom parts too", () => {
    const v = document.querySelector<HTMLElement>('[data-testid="viewport"]');
    return v?.dataset["ready"] === "true" && (v.dataset["notDrawn"] ?? "") === "" && (v.dataset["standIns"] ?? "") === "";
  }, null, { timeoutMs: 120_000, diag: readPlaced });
  if (!(await page.evaluate(readPlaced, null)).section) await press(ctx, "Section switch", '[data-testid="toolbar.section"]');
  if (!(await page.evaluate(pickView, "Side"))) throw new Error("capture: the toolbar has no Side view");
  await press(ctx, `${part} in the tree`, `[data-testid="rail.nav-row"][data-part="${part}"]`);
  await waitFor(page, `${part} in the inspector`, () => document.querySelector('[data-testid="insp.placement"]') !== null, null, { diag: readPlaced });
  await press(ctx, "Placement button in the inspector", '[data-testid="insp.placement"]');
  await waitFor(page, "the design check's word on the shapes", () => ["good", "bad"].includes(document.querySelector<HTMLElement>('[data-testid="assembly.interference"]')?.dataset["tone"] ?? ""), null, { timeoutMs: 120_000, diag: readPlaced });
  await treePictures(page);
  await settle(page, 800);
  return page.evaluate(readPlaced, null);
}

export const CUSTOM = ["carrier", "light_strip", "sled"] as const;

export default async function drive(ctx: DriveContext): Promise<unknown> {
  await requireEmbed(ctx.page);
  const unready = (await ctx.paneReady?.()) ?? null;
  if (unready !== null) throw new Error(`capture: ${unready}`);
  const state = await openPlacementOf(ctx, "carrier");
  requirePlaced(state, "carrier", CUSTOM);
  return state;
}
