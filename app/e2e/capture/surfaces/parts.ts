/** What the `s-parts-*` drives share: the Parts tab opened by its tab, and a part opened by its own. */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { REPO_ROOT } from "../../bar/paths.ts";
import { seedEmbedThreads } from "../embed.ts";
import { Hooks, readRecorded, settle, waitFor, type DriveContext, type HistoryStepLike } from "../hooks.ts";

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
    params: all("parts.param").map((p) => ({ name: p.dataset["param"] ?? "", value: [p.querySelector("input")?.value ?? "", p.querySelector(".rw-params__unit")?.textContent ?? ""].join(" ").trim() })),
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
  /** The size on the tag beside the handle in the view. */
  tag: string;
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
    tag: document.querySelector('[data-testid="parts.handle.tag"]')?.textContent?.trim() ?? "",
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

/** The dialog once the view shows the part as `what` (`data-showing`). */
export async function showing({ page }: DriveContext, what: string): Promise<DialogState> {
  await waitFor(
    page,
    `the view showing ${what}`,
    (want: string) => {
      const v = document.querySelector<HTMLElement>('[data-testid="parts.view"]');
      return v?.dataset["showing"] === want && v.dataset["state"] === "ready";
    },
    what,
  );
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
  const builds = /too large: .+ Use ([\d.]+ mm), which builds/i.exec(d.said)?.[1];
  if (builds === undefined) throw new Error(`capture: the dialog says ${d.said || "nothing"}`);
  if (!d.tag.endsWith(builds)) throw new Error(`capture: the tag on the model says "${d.tag}", not the size that is drawn: ${builds}`);
  if (!d.preview || !/not applied/.test(d.notApplied)) throw new Error("capture: the view does not say that its preview is not applied");
  if (!d.notApplied.includes(builds)) throw new Error(`capture: the view says "${d.notApplied}", not which size it shows: ${builds} builds`);
}

/** Who did what to the open part, as the page says it; plain data. */
export interface AgentWork {
  marked: string[];
  legend: string;
  history: { title: string; agent: boolean }[];
  cards: { title: string; rows: Record<string, string> }[];
  /** What the agent's pane says of the person's change, and the name on its mark on the model. */
  picked: string;
  yours: string;
}

export function readAgentWork(): AgentWork {
  const all = (id: string) => [...document.querySelectorAll<HTMLElement>(`[data-testid="${id}"]`)];
  const text = (el: Element | null | undefined) => el?.textContent?.trim() ?? "";
  return {
    marked: all("parts.feature").flatMap((f) => (f.dataset["agent"] === undefined ? [] : [text(f.querySelector(".rw-feature-row__name"))])),
    legend: text(document.querySelector('[data-testid="parts.features.legend"]')),
    history: all("history.step").map((s) => ({ title: text(s.querySelector(".rw-step__name")), agent: s.querySelector('[data-icon="agent"]') !== null })),
    cards: all("parts.agent-step").map((c) => ({ title: text(c.querySelector(".rw-agent-step__title")), rows: Object.fromEntries([...c.querySelectorAll<HTMLElement>("[data-row]")].map((r) => [r.dataset["row"] ?? "", text(r.querySelector("dd"))])) })),
    picked: text(document.querySelector('[data-testid="parts.agent-picked"]')),
    yours: text(document.querySelector('[data-testid="parts.yours"]')),
  };
}

/** A step's card in the conversation (runs in each frame of the pane); null in a frame that is none. */
export function readChatCard(): { title: string; rows: Record<string, string>; whole: boolean; picture: boolean } | null {
  const root = document.querySelector('[data-tool="part_edit"]');
  if (root === null) return null;
  const text = (sel: string) => root.querySelector(sel)?.textContent?.trim() ?? "";
  const list = [...(root.querySelector('[data-testid="rw.step-card.numbers"]')?.children ?? [])].map((c) => c.textContent?.trim() ?? "");
  // The conversation gives a card its height once the card has said what it needs.
  const whole = root.getBoundingClientRect().bottom <= innerHeight + 1;
  // Its section comes with the tool's result, where the session put one in.
  const picture = (root.querySelector<HTMLImageElement>('[data-testid="rw.step-card.picture"]')?.naturalWidth ?? 0) > 0;
  return { whole, picture, title: text('[data-testid="rw.step-card.title"]'), rows: Object.fromEntries(list.flatMap((name, i) => (i % 2 === 0 ? [[name.toLowerCase(), list[i + 1] ?? ""]] : []))) };
}

/** What the conversation cuts of its tool rows, each by its text (runs in the pane's guest). The app has the rows wrap (`apps/desktop/src/paneStyle.ts`). */
export function readCutRows(): string[] {
  return [...document.querySelectorAll<HTMLElement>('[data-testid="app-tool-row"]')].flatMap((row) =>
    [...row.querySelectorAll<HTMLElement>('[data-testid="app-tool-row-label"] *, [data-testid="app-tool-row-summary"]')].filter((e) => getComputedStyle(e).overflowX !== "visible" && e.scrollWidth > e.clientWidth + 1).map((e) => e.textContent?.trim() ?? ""),
  );
}

/** A canned thread's `part_edit` calls: what its cards say of each step. */
export function cannedSteps(page: "s-parts-studio" | "s-parts-agent"): { part: string; step: number; title: string; volume: number }[] {
  const { threads } = JSON.parse(readFileSync(join(REPO_ROOT, "app/e2e/fixtures/threads", `${page}.json`), "utf8")) as { threads: { messages: { steps?: { tool: string; input: { part: string; label: string }; output: { numbers: { volume_mm3: number } }; card?: { ref: string } }[] }[] }[] };
  return threads.at(-1)!.messages.flatMap((m) => (m.steps ?? []).filter((s) => s.tool === "part_edit").map((s) => ({ part: s.input.part, step: Number(/(\d+)$/.exec(s.card?.ref ?? "")?.[1]), title: s.input.label, volume: s.output.numbers.volume_mm3 })));
}

/** Throws unless the project's history has each step the thread tells of, as it tells it. The stand-in's volumes are made up, so they are not compared. */
export function requireTold(told: ReturnType<typeof cannedSteps>, history: readonly HistoryStepLike[], standIn: boolean): void {
  if (told.length === 0) throw new Error("capture: the thread tells of no step");
  for (const t of told) {
    const step = history.find((s) => s.seq === t.step);
    if (step?.title !== t.title || step.origin !== "mcp") throw new Error(`capture: the thread calls step ${t.step} "${t.title}" and the history has "${step?.title ?? "none"}" by ${step?.origin ?? "nobody"}`);
    const made = step.parts?.find((p) => p.part === t.part)?.numbers?.volume_mm3;
    if (!standIn && (made === undefined || Math.abs(made - t.volume) > 1)) throw new Error(`capture: the thread gives ${t.title} ${t.volume} mm³ and it measured ${made ?? "nothing"}`);
  }
}

/** Puts the surface's canned thread in the pane, and answers with its cards once they agree with the history. */
export async function openTold(ctx: DriveContext, page: "s-parts-studio" | "s-parts-agent"): Promise<{ chat: unknown; cards: AgentWork["cards"]; cut: string[]; pictures: string[]; standIn: boolean }> {
  const told = cannedSteps(page);
  const { steps, standIn } = await readRecorded(ctx.rpcUrl, told[0]?.part ?? "");
  requireTold(told, steps, standIn);
  const chat = await Hooks.seedOnly(ctx.rpcUrl, (hooks) => seedEmbedThreads(ctx, hooks, page));
  const deadline = Date.now() + 30_000;
  const whole = Date.now() + 10_000;
  for (;;) {
    const cards = ((await ctx.guest?.()?.evaluateFrames(readChatCard, null)) ?? []).filter((c) => c !== null);
    const missing = told.filter((t) => !cards.some((c) => c.title === t.title && (c.rows["expected"] ?? "") !== "" && (c.rows["measured"] ?? "") !== ""));
    // Now and then the conversation misses what height a card asked for last, and keeps it cut: the capture's record says so.
    const cut = cards.filter((c) => !c.whole).map((c) => c.title);
    const rows = missing.length === 0 ? ((await ctx.guest?.()?.evaluate(readCutRows, null)) ?? []) : [];
    if (rows.length > 0) throw new Error(`capture: the conversation cuts its tool rows: ${rows.join("; ")}`);
    if (missing.length === 0 && (cut.length === 0 || Date.now() > whole)) return { chat, cards: cards.map(({ title, rows }) => ({ title, rows })), cut, pictures: cards.filter((c) => c.picture).map((c) => c.title), standIn };
    if (Date.now() > deadline) throw new Error(`capture: the conversation has no card with numbers for ${missing.map((m) => m.title).join(", ")}: ${JSON.stringify(cards)}`);
    await settle(ctx.page, 300);
  }
}

/** Throws unless the marks, the history and the newest card say what `want` does. The stand-in worker's shapes do not say what made each face, so nothing is marked on them. */
export function requireAgentWork(work: AgentWork, want: { marked: readonly string[]; steps: readonly { title: string; agent: boolean }[]; changed: string }, standIn = false): void {
  const told = work.history.slice(-want.steps.length);
  const says = (steps: AgentWork["history"]) => steps.map((s) => `${s.title}${s.agent ? " (agent)" : ""}`).join(", ") || "nothing";
  if (says(told) !== says([...want.steps])) throw new Error(`capture: the history ends with ${says(told)}, not ${says([...want.steps])}`);
  if (work.marked.join() !== want.marked.join() || work.legend === "") throw new Error(`capture: marked as the agent's are ${work.marked.join(", ") || "none"}, not ${want.marked.join(", ")}: does the session record what a step did to a part?`);
  const [card] = work.cards;
  const last = want.steps.findLast((s) => s.agent)?.title;
  if (card?.title !== last) throw new Error(`capture: the newest step card is ${card?.title ?? "missing"}, not ${last ?? "none"}`);
  if (!work.picked.startsWith(`You changed ${want.changed}.`)) throw new Error(`capture: the agent's pane says "${work.picked}" of the person's change, not that ${want.changed} was picked up`);
  if (!standIn && !work.yours.startsWith(want.changed)) throw new Error(`capture: marked on the model as the person's change is ${work.yours || "nothing"}, not ${want.changed}`);
  for (const row of ["expected", "measured"]) if ((card?.rows[row] ?? "") === "") throw new Error(`capture: the card of ${card!.title} does not say what was ${row}`);
}
