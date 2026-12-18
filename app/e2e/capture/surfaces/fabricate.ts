/**
 * What the Fabricate surface drives share (`s-fab-*`, component-export B3):
 * picking parts in the tree, opening the Fabricate tab, setting the Export
 * parts panel, and waiting for the dry run to answer. Everything is reached
 * by clicking the controls a person would; the test ids and `data-state`
 * values are the panel's (`apps/web/src/pages/fabricate`).
 *
 * Every check throws: a capture that did not reach its state must fail, not
 * produce a picture of the wrong state.
 */
import type { PageLike } from "../../regions.ts";
import { requireEmbed, settle, waitFor, type DriveContext } from "../hooks.ts";

/** One Files row as the page shows it. */
export interface FabRow {
  component: string;
  file: string;
  bytes: number;
  status: string;
  text: string;
}

export interface FabState {
  page: string;
  title: string;
  subtitle: string;
  chips: string[];
  format: string;
  primary: { state: string; label: string; disabled: boolean } | null;
  rows: FabRow[];
  skipped: string[];
}

/** The pane mounted and ready, then the parts tree, as every project surface starts. */
export async function projectReady({ page, paneReady }: DriveContext): Promise<void> {
  await requireEmbed(page);
  const unready = (await paneReady?.()) ?? null;
  if (unready !== null) throw new Error(`capture: ${unready}`);
  await waitFor(page, "the parts tree", () => document.querySelectorAll('[role="treeitem"]').length > 0, null);
}

/**
 * The common start of a Fabricate drive: the project ready, `ids` picked in
 * the tree, the Fabricate tab open, Include children and Merge set, and
 * `format` chosen when given (a drive that must see an answer first chooses
 * its own).
 */
export async function setUpPanel(ctx: DriveContext, ids: readonly string[], { children, merge, format }: { children: boolean; merge: boolean; format?: string }): Promise<void> {
  const { page } = ctx;
  await projectReady(ctx);
  await pickInTree(page, ids);
  await openFabricate(page);
  await setCheck(page, "fabricate.include-children", children);
  await setCheck(page, "fabricate.merge", merge);
  if (format !== undefined) await chooseFormat(page, format);
}

/** Throws unless the panel's chips are `ids`, in order. */
export function requireChips(state: FabState, ids: readonly string[]): void {
  if (state.chips.join() !== ids.join()) throw new Error(`capture: the chips are ${state.chips.join(", ")}, not ${ids.join(" and ")}`);
}

/** Selects the tree rows of `ids`, the first by a plain click and the rest added with Cmd, as a person picks several. */
async function pickInTree(page: PageLike, ids: readonly string[]): Promise<void> {
  const missing = await page.evaluate((want: readonly string[]) => {
    const gone: string[] = [];
    want.forEach((id, i) => {
      const row = document.querySelector<HTMLElement>(`[role="treeitem"][data-part="${id}"]`);
      if (row === null) {
        gone.push(id);
        return;
      }
      row.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true, metaKey: i > 0 }));
    });
    return gone;
  }, ids);
  if (missing.length > 0) throw new Error(`capture: no tree row for ${missing.join(", ")}`);
  await waitFor(page, `the tree selection ${ids.join(", ")}`, (want: readonly string[]) => want.every((id) => document.querySelector(`[role="treeitem"][data-part="${id}"]`)?.getAttribute("aria-selected") === "true"), ids);
}

/** Opens the Fabricate tab from the Design tab row and waits for its page and panel. */
async function openFabricate(page: PageLike): Promise<void> {
  const clicked = await page.evaluate(() => {
    const tab = [...document.querySelectorAll<HTMLElement>('[data-testid="workspace.local-tab"]')].find((t) => t.textContent?.trim() === "Fabricate");
    tab?.click();
    return tab !== undefined;
  }, null);
  if (!clicked) throw new Error("capture: no Fabricate tab under Design");
  await waitFor(page, "the Fabricate page and Export parts panel", () => document.querySelector('[data-testid="fabricate-page"]') !== null && document.querySelector('[data-testid="fabricate.panel"]') !== null, null);
}

/** Sets a panel checkbox by its test id (a click, as a person would), when it is not already as wanted. */
async function setCheck(page: PageLike, testId: string, on: boolean): Promise<void> {
  const found = await page.evaluate(
    ({ id, want }: { id: string; want: boolean }) => {
      const box = document.querySelector<HTMLInputElement>(`[data-testid="${id}"]`);
      if (box === null) return false;
      if (box.checked !== want) box.click();
      return true;
    },
    { id: testId, want: on },
  );
  if (!found) throw new Error(`capture: no ${testId} in the panel`);
}

/** Chooses a format card. */
export async function chooseFormat(page: PageLike, format: string): Promise<void> {
  const state = await page.evaluate((f: string) => {
    const card = document.querySelector<HTMLElement>(`[data-testid="fabricate.format.${f}"]`);
    if (card === null) return "missing";
    if (card.dataset["state"] !== "enabled") return `disabled (${card.title})`;
    card.click();
    return "ok";
  }, format);
  if (state !== "ok") throw new Error(`capture: the ${format} card is ${state}`);
}

/** Reads the page and panel as the bar tooling sees them. */
export function readFab(): FabState {
  const q = (id: string) => document.querySelector<HTMLElement>(`[data-testid="${id}"]`);
  const button = q("fabricate.export") as HTMLButtonElement | null;
  return {
    page: q("fabricate-page")?.dataset["state"] ?? "",
    title: q("page.title")?.textContent?.trim() ?? "",
    subtitle: (q("fabricate.subtitle") ?? q("fabricate.result.folder"))?.textContent?.trim() ?? "",
    chips: [...document.querySelectorAll<HTMLElement>('[data-testid="fabricate.chip"]')].map((c) => c.dataset["id"] ?? ""),
    format: q("fabricate.format")?.dataset["value"] ?? "",
    primary: button === null ? null : { state: button.dataset["state"] ?? "", label: button.textContent?.trim() ?? "", disabled: button.disabled },
    // Under a preview one ready file has no table: the panel's file card carries the same `data-*`.
    rows: [...document.querySelectorAll<HTMLElement>('[data-testid="fabricate.files.row"]')].concat(document.querySelector('[data-testid="fabricate.files.row"]') === null ? [...document.querySelectorAll<HTMLElement>('[data-testid="fabricate.summary.file"]')] : []).map((r) => ({
      component: r.dataset["component"] ?? "",
      file: r.dataset["file"] ?? "",
      bytes: Number(r.dataset["bytes"]),
      status: r.dataset["status"] ?? "",
      text: r.textContent?.trim() ?? "",
    })),
    skipped: (q("fabricate.skipped-note")?.dataset["ids"] ?? "").split(",").filter((s) => s !== ""),
  };
}

/** Waits for the dry run of the panel as it stands: the page out of `computing`, in one of `states`. */
export async function answered(page: PageLike, states: readonly string[] = ["ready", "warning"]): Promise<FabState> {
  await waitFor(page, `the dry run's answer (page ${states.join(" or ")})`, (want: readonly string[]) => want.includes(document.querySelector<HTMLElement>('[data-testid="fabricate-page"]')?.dataset["state"] ?? ""), states, {
    diag: () => ({ page: document.querySelector<HTMLElement>('[data-testid="fabricate-page"]')?.dataset["state"], error: document.querySelector('[data-testid="fabricate.error"]')?.textContent }),
  });
  return page.evaluate(readFab, null);
}

/** The row thumbnails' preview call, as the Files table reports it. */
export interface FabThumbs {
  state: string;
  solidThumbs: number;
  previewMs: number | null;
  previewBytes: number | null;
  triangles: number | null;
  renderMs: number | null;
}

/**
 * Waits for the Files rows' thumbnails to settle (the exported solids drawn,
 * or the model thumbnails kept when they cannot be) and returns what the
 * preview call cost. Fails when a row is left without a solid picture while
 * the table says the pictures are ready.
 */
export async function thumbsSettled(page: PageLike): Promise<FabThumbs> {
  await waitFor(page, "the Files rows' thumbnails", () => ["ready", "fallback"].includes(document.querySelector<HTMLElement>('[data-testid="fabricate.files"]')?.dataset["thumbs"] ?? ""), null, {
    diag: () => ({ thumbs: document.querySelector<HTMLElement>('[data-testid="fabricate.files"]')?.dataset["thumbs"] }),
  });
  const t = await page.evaluate(() => {
    const d = document.querySelector<HTMLElement>('[data-testid="fabricate.files"]')!.dataset;
    const num = (v: string | undefined) => (v === undefined ? null : Number(v));
    const thumbs = [...document.querySelectorAll<HTMLElement>('[data-testid="fabricate.files.thumb"]')];
    return {
      state: d["thumbs"] ?? "",
      solidThumbs: thumbs.filter((e) => e.dataset["source"] === "solid").length,
      rows: document.querySelectorAll('[data-testid="fabricate.files.row"]').length,
      previewMs: num(d["previewMs"]),
      previewBytes: num(d["previewBytes"]),
      triangles: num(d["previewTriangles"]),
      renderMs: num(d["thumbsMs"]),
    };
  }, null);
  if (t.state === "ready" && t.solidThumbs !== t.rows) throw new Error(`capture: ${t.solidThumbs} of ${t.rows} rows show the exported solid`);
  return { state: t.state, solidThumbs: t.solidThumbs, previewMs: t.previewMs, previewBytes: t.previewBytes, triangles: t.triangles, renderMs: t.renderMs };
}

/** The kit's `body` with Include children, as STL (mockup 07): ten files, the parachute skipped. Returns what the page shows. */
export async function bodyAndChildren(ctx: DriveContext): Promise<FabState> {
  const { page } = ctx;
  await setUpPanel(ctx, ["body"], { children: true, merge: false, format: "stl" });
  const state = await answered(page, ["ready"]);
  requireChips(state, ["body"]);
  if (state.format !== "stl") throw new Error(`capture: the chosen format is ${state.format}`);
  if (state.rows.length < 2) throw new Error(`capture: ${state.rows.length} Files rows; body and children write several files`);
  if (state.rows.some((r) => r.status !== "ready")) throw new Error(`capture: not every row is Ready: ${state.rows.map((r) => `${r.file} ${r.status}`).join(", ")}`);
  if (!state.skipped.includes("chute")) throw new Error(`capture: the parachute is not reported skipped (${state.skipped.join(", ") || "nothing skipped"})`);
  if (state.primary?.state !== "choose-folder") throw new Error(`capture: the primary button is ${JSON.stringify(state.primary)}, not Choose folder…`);
  await settle(page);
  return state;
}
