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

/** Opens a feature's menu and presses one of its actions. */
function pressInMenu({ feature, action }: { feature: string; action: string }): string | null | Promise<string | null> {
  const row = [...document.querySelectorAll<HTMLElement>('[data-testid="parts.feature"]')].find((f) => f.querySelector(".rw-feature-row__name")?.textContent === feature);
  if (row === undefined) return `no feature is called ${feature}`;
  const { left, top } = row.getBoundingClientRect();
  row.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: left + 20, clientY: top + 8 }));
  // The menu is drawn before the next task.
  return new Promise((done) =>
    setTimeout(() => {
      const item = [...document.querySelectorAll<HTMLElement>('[role="menuitem"]')].find((i) => i.textContent?.trim().startsWith(action));
      item?.click();
      done(item === undefined ? `${feature} has no ${action} in its menu` : null);
    }, 200),
  );
}

export async function featureMenu({ page }: DriveContext, feature: string, action: string): Promise<void> {
  const wrong = await page.evaluate(pressInMenu, { feature, action });
  if (wrong !== null) throw new Error(`capture: ${wrong}`);
}

/** Moves the rollback bar to just after a feature, and waits for the part as it stood there, with nothing chosen. */
export async function rollTo(ctx: DriveContext, feature: string): Promise<void> {
  await featureMenu(ctx, feature, "Roll to here");
  await ctx.page.evaluate(() => void document.body.dispatchEvent(new KeyboardEvent("keydown", { key: " ", code: "Space", bubbles: true, cancelable: true })), null);
  await waitFor(
    ctx.page,
    `the part as it stood after ${feature}`,
    () => {
      const v = document.querySelector<HTMLElement>('[data-testid="parts.view"]');
      return v?.dataset["showing"] === "rolled" && v.dataset["state"] === "ready";
    },
    null,
  );
}

function hover(words: string): { x: number; y: number } | null {
  const probe = (window as unknown as { __rwParts?: { topo(kind: string): { words: string; at: { x: number; y: number } | null }[] } }).__rwParts;
  // Of several with the same words the one lowest on screen, which is nearest to the viewer.
  const at = (probe?.topo("face") ?? []).flatMap((t) => (t.words === words && t.at !== null ? [t.at] : [])).toSorted((a, b) => b.y - a.y)[0] ?? null;
  if (at !== null) document.querySelector('[data-testid="parts.view"] canvas')?.dispatchEvent(new PointerEvent("pointermove", { clientX: at.x, clientY: at.y, bubbles: true }));
  return at;
}

/** Puts the pointer on a face by its words, and requires the tooltip and the row of the feature that made it. Returns the tooltip. */
export async function pointAt({ page }: DriveContext, words: string, maker: string): Promise<string> {
  const read = (): { tip: string; row: string } => ({ tip: document.querySelector('[data-testid="parts.tip"] .rw-part-picking__words')?.textContent ?? "", row: document.querySelector('[data-testid="parts.feature"][data-over="true"] .rw-feature-row__name')?.textContent ?? "" });
  // A shape that has just been drawn may be drawn again when its names come, which lets go of the pointer.
  let got = { tip: "", row: "" };
  for (let tries = 0; tries < 20; tries++) {
    if ((await page.evaluate(hover, words)) === null) throw new Error(`capture: no face in sight is called ${words}`);
    await settle(page, 300);
    got = await page.evaluate(read, null);
    if (got.tip === words && got.row === maker) return got.tip;
  }
  throw new Error(`capture: the pointer is on ${got.tip || "nothing"}, made by ${got.row || "nothing"}, not on ${words} of ${maker}`);
}

export interface DialogState {
  title: string;
  state: string;
  refs: string[];
  fields: { name: string; value: string }[];
  said: string;
  preview: boolean;
  notApplied: string;
}

/** The open dialog as a person reads it; plain data. */
export function readDialog(): DialogState | null {
  const d = document.querySelector<HTMLElement>('[data-testid="parts.dialog"]');
  if (d === null) return null;
  const all = (id: string) => [...d.querySelectorAll<HTMLElement>(`[data-testid="${id}"]`)];
  return {
    title: d.querySelector("h2")?.textContent?.trim() ?? "",
    state: d.dataset["state"] ?? "",
    refs: all("parts.dialog.ref").map((r) => r.querySelector(".rw-feature-refs__words")?.textContent?.trim() ?? ""),
    fields: all("parts.dialog.field").flatMap((f) => {
      const input = f.querySelector<HTMLInputElement>(".rw-feature-field__input");
      return input === null ? [] : [{ name: f.dataset["field"] ?? "", value: input.value }];
    }),
    said: d.querySelector('[data-testid="parts.dialog.said"] p')?.textContent?.trim() ?? "",
    preview: d.querySelector('[data-testid="parts.dialog.preview"]')?.getAttribute("aria-checked") === "true",
    notApplied: document.querySelector('[data-testid="parts.view.preview"]')?.textContent?.trim() ?? "",
  };
}

function typeInto({ field, value }: { field: string; value: string }): boolean {
  const input = document.querySelector<HTMLInputElement>(`[data-testid="parts.dialog.field"][data-field="${field}"] .rw-feature-field__input`);
  if (input === null) return false;
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
  return true;
}

/** Opens a feature's dialog, types one size, and waits until the part was tried with it. */
export async function tryFeature(ctx: DriveContext, feature: string, field: string, value: string): Promise<DialogState> {
  const { page } = ctx;
  const answered = (typed: string | null): boolean => {
    const d = document.querySelector<HTMLElement>('[data-testid="parts.dialog"]');
    return d !== null && (d.dataset["state"] === "ready" || d.dataset["state"] === "failed") && (typed === null || [...d.querySelectorAll("input")].some((i) => i.value === typed));
  };
  await featureMenu(ctx, feature, "Edit");
  await waitFor(page, `the dialog of ${feature}`, answered, null);
  if (!(await page.evaluate(typeInto, { field, value }))) throw new Error(`capture: the dialog of ${feature} has no field ${field}`);
  await settle(page, 200);
  await waitFor(page, `${feature} tried with ${value}`, answered, value);
  await settle(page, 500);
  const state = await page.evaluate(readDialog, null);
  if (state === null) throw new Error("capture: the dialog closed");
  return state;
}

/** Throws unless the dialog says that `value` is too large, for what, and what builds, over a preview that is not applied. */
export function requireTooLarge(d: DialogState, field: string, value: string): void {
  const typed = d.fields.find((f) => f.name === field)?.value;
  if (typed !== value) throw new Error(`capture: ${field} reads ${typed ?? "nothing"}, not ${value}`);
  if (d.refs.length === 0 || d.refs.some((r) => /^(A|An) (edge|face)$|[`|:]/.test(r))) throw new Error(`capture: what is picked is not in words: ${d.refs.join("; ") || "nothing"}`);
  if (!(d.said.includes(`${value} is too large for `) && /It builds at [\d.]+ mm/.test(d.said))) throw new Error(`capture: the dialog says ${d.said || "nothing"}`);
  if (!d.preview || d.notApplied === "") throw new Error("capture: the view does not say that its preview is not applied");
}

/** Who did what to the open part, as the page says it; plain data. */
export interface AgentWork {
  marked: string[];
  legend: string;
  history: { title: string; agent: boolean }[];
  cards: { title: string; rows: Record<string, string> }[];
}

export function readAgentWork(): AgentWork {
  const all = (id: string) => [...document.querySelectorAll<HTMLElement>(`[data-testid="${id}"]`)];
  const text = (el: Element | null | undefined) => el?.textContent?.trim() ?? "";
  return {
    marked: all("parts.feature").flatMap((f) => (f.dataset["agent"] === undefined ? [] : [text(f.querySelector(".rw-feature-row__name"))])),
    legend: text(document.querySelector('[data-testid="parts.features.legend"]')),
    history: all("history.step").map((s) => ({ title: text(s.querySelector(".rw-step__name")), agent: s.querySelector('[data-icon="agent"]') !== null })),
    cards: all("parts.agent-step").map((c) => ({ title: text(c.querySelector(".rw-agent-step__title")), rows: Object.fromEntries([...c.querySelectorAll<HTMLElement>("[data-row]")].map((r) => [r.dataset["row"] ?? "", text(r.querySelector("dd"))])) })),
  };
}

/** Throws unless the marks, the history and the newest card say what `want` does. */
export function requireAgentWork(work: AgentWork, want: { marked: readonly string[]; steps: readonly { title: string; agent: boolean }[] }): void {
  const told = work.history.slice(-want.steps.length);
  const says = (steps: AgentWork["history"]) => steps.map((s) => `${s.title}${s.agent ? " (agent)" : ""}`).join(", ") || "nothing";
  if (says(told) !== says([...want.steps])) throw new Error(`capture: the history ends with ${says(told)}, not ${says([...want.steps])}`);
  if (work.marked.join() !== want.marked.join() || work.legend === "") throw new Error(`capture: marked as the agent's are ${work.marked.join(", ") || "none"}, not ${want.marked.join(", ")}: does the session record what a step did to a part?`);
  const [card] = work.cards;
  const last = want.steps.findLast((s) => s.agent)?.title;
  if (card?.title !== last) throw new Error(`capture: the newest step card is ${card?.title ?? "missing"}, not ${last ?? "none"}`);
  for (const row of ["expected", "measured"]) if ((card?.rows[row] ?? "") === "") throw new Error(`capture: the card of ${card!.title} does not say what was ${row}`);
}
