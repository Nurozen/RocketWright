/** What the `s-parts-*` drives share: the Parts tab opened by its tab, and a part opened by its own. */
import { settle, waitFor, type DriveContext } from "../hooks.ts";

export interface PartsState {
  open: string;
  tabs: { part: string; name: string; state: string; open: boolean }[];
  features: { name: string; kind: string; status: string }[];
  params: { name: string; value: string }[];
  view: { part: string; state: string; looking: string; name: string } | null;
}

/** The page as a person reads it; plain data. */
export function readParts(): PartsState | null {
  const root = document.querySelector<HTMLElement>('[data-testid="parts"]');
  if (root === null) return null;
  const all = (id: string) => [...document.querySelectorAll<HTMLElement>(`[data-testid="${id}"]`)];
  const view = document.querySelector<HTMLElement>('[data-testid="parts.view"]');
  return {
    open: root.dataset["open"] ?? "",
    tabs: all("parts.tab").map((t) => ({ part: t.dataset["part"] ?? "", name: t.textContent?.trim() ?? "", state: t.dataset["state"] ?? "", open: t.getAttribute("aria-selected") === "true" })),
    features: all("parts.feature").map((f) => ({ name: f.textContent?.trim() ?? "", kind: f.dataset["kind"] ?? "", status: f.dataset["status"] ?? "" })),
    params: all("parts.param").map((p) => ({ name: p.dataset["param"] ?? "", value: p.querySelector("input")?.value ?? "" })),
    view:
      view === null
        ? null
        : {
            part: view.dataset["part"] ?? "",
            state: view.dataset["state"] ?? "",
            looking: document.querySelector<HTMLElement>('[data-testid="parts.view-cube"]')?.dataset["view"] ?? "",
            name: document.querySelector('[data-testid="parts.view.name"]')?.textContent?.trim() ?? "",
          },
  };
}

function clickTab(label: string): boolean {
  const tab = [...document.querySelectorAll<HTMLElement>('.rw-local-tabs [role="tab"]')].find((t) => t.textContent?.trim() === label);
  tab?.click();
  return tab !== undefined;
}

/** Opens the Parts tab and the part `id`, and waits until it is drawn from its last build. */
export async function openPart({ page }: DriveContext, id: string): Promise<PartsState> {
  if (!(await page.evaluate(clickTab, "Parts"))) throw new Error("capture: Design has no Parts tab");
  await waitFor(page, `the part ${id} among the tabs`, (part: string) => document.querySelector(`[data-testid="parts.tab"][data-part="${part}"]`) !== null, id);
  await page.evaluate((part: string) => document.querySelector<HTMLElement>(`[data-testid="parts.tab"][data-part="${part}"]`)?.click(), id);
  await waitFor(
    page,
    `the part ${id} drawn`,
    (part: string) => {
      const v = document.querySelector<HTMLElement>('[data-testid="parts.view"]');
      return v?.dataset["part"] === part && v.dataset["state"] === "ready";
    },
    id,
  );
  await settle(page, 500);
  const state = await page.evaluate(readParts, null);
  if (state === null || state.view === null) throw new Error("capture: the Parts page closed");
  return state;
}

/** Throws unless the page shows `want`. */
export function requireParts(state: PartsState, want: { open: string; features: number; params: readonly string[] }): void {
  if (state.open !== want.open || state.view?.part !== want.open) throw new Error(`capture: the open part is ${state.open} and the view shows ${state.view?.part ?? "none"}, not ${want.open}`);
  if (state.features.length !== want.features) throw new Error(`capture: ${want.open} lists ${state.features.length} features, not ${want.features}`);
  const failed = state.features.filter((f) => f.status !== "ok");
  if (failed.length > 0) throw new Error(`capture: not built: ${failed.map((f) => `${f.name} (${f.status})`).join(", ")}`);
  if (state.params.map((p) => p.name).join() !== want.params.join()) throw new Error(`capture: the parameters are ${state.params.map((p) => p.name).join(", ")}, not ${want.params.join(", ")}`);
  const empty = state.params.find((p) => p.value === "");
  if (empty !== undefined) throw new Error(`capture: the parameter ${empty.name} shows no value`);
}
