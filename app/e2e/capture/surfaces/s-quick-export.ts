/**
 * `s-quick-export` (mockup 10): on Assembly, with the inspector and the chat
 * in place, the Fins row's context menu with its Quick export flyout open
 * and All 3 chosen, the three numbered files listed. Every check throws: a
 * capture that did not reach this state must fail.
 */
import { settle, waitFor, type DriveContext } from "../hooks.ts";
import { projectReady } from "./fabricate.ts";

const MENU = '[data-testid="tree.context-menu.list"]';

interface QuickState {
  page: string;
  menu: string[];
  state: string;
  summary: string;
  instances: string;
  format: string;
  formats: { format: string; state: string }[];
  files: string[];
  primary: { state: string; label: string; disabled: boolean } | null;
  inspector: string;
  picture: string;
}

function readQuick(): QuickState {
  const q = (id: string) => document.querySelector<HTMLElement>(`[data-testid="${id}"]`);
  const button = q("quick-export.choose-folder") as HTMLButtonElement | null;
  return {
    page: q("assembly") === null ? "" : "assembly",
    menu: [...(document.querySelector('[data-testid="tree.context-menu.list"]')?.querySelectorAll<HTMLElement>(':scope > li > [role="menuitem"]') ?? [])].map((i) => i.textContent?.trim() ?? ""),
    state: q("quick-export")?.dataset["state"] ?? "",
    summary: q("quick-export.summary")?.textContent?.trim() ?? "",
    instances: q("quick-export.instances")?.dataset["value"] ?? "",
    format: q("quick-export.format")?.dataset["value"] ?? "",
    formats: [...document.querySelectorAll<HTMLElement>('[data-testid^="quick-export.format."][role="radio"]')].map((f) => ({ format: f.dataset["testid"]?.slice("quick-export.format.".length) ?? "", state: f.dataset["state"] ?? "" })),
    files: [...document.querySelectorAll<HTMLElement>('[data-testid="quick-export.file"]')].map((f) => f.dataset["file"] ?? ""),
    primary: button === null ? null : { state: button.dataset["state"] ?? "", label: button.textContent?.trim() ?? "", disabled: button.disabled },
    inspector: q("inspector")?.dataset["part"] ?? "",
    picture: q("quick-export.picture")?.dataset["source"] ?? "",
  };
}

export default async function drive(ctx: DriveContext): Promise<unknown> {
  const { page } = ctx;
  await projectReady(ctx);
  const opened = await page.evaluate(() => {
    const row = document.querySelector<HTMLElement>('[role="treeitem"][data-part="fins"]');
    if (row === null) return false;
    const box = row.getBoundingClientRect();
    row.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2, clientX: box.x + box.width * 0.8, clientY: box.y + box.height / 2 }));
    return true;
  }, null);
  if (!opened) throw new Error("capture: no Fins row in the tree");
  await waitFor(page, "the Fins row's context menu", (selector: string) => document.querySelector(selector) !== null, MENU);
  const item = await page.evaluate(() => {
    const el = document.querySelector<HTMLElement>('[data-testid="tree.context-menu.quick-export"]');
    el?.click();
    return el !== null;
  }, null);
  if (!item) throw new Error("capture: the menu has no Quick export");
  await waitFor(page, "the Quick export flyout's first answer", () => ["ready", "error"].includes(document.querySelector<HTMLElement>('[data-testid="quick-export"]')?.dataset["state"] ?? ""), null, {
    diag: () => ({ state: document.querySelector<HTMLElement>('[data-testid="quick-export"]')?.dataset["state"], error: document.querySelector('[data-testid="quick-export.error"]')?.textContent }),
  });
  const all = await page.evaluate(() => {
    const el = document.querySelector<HTMLElement>('[data-testid="quick-export.instances.all"]');
    el?.click();
    return el?.textContent?.trim() ?? null;
  }, null);
  if (all === null) throw new Error("capture: the flyout offers no All instances");
  await waitFor(
    page,
    "the flyout's answer for every fin",
    () => {
      const flyout = document.querySelector<HTMLElement>('[data-testid="quick-export"]');
      return flyout?.dataset["state"] === "ready" && document.querySelector<HTMLElement>('[data-testid="quick-export.instances"]')?.dataset["value"] === "all" && flyout.dataset["files"] === "3";
    },
    null,
    { diag: () => ({ state: document.querySelector<HTMLElement>('[data-testid="quick-export"]')?.dataset["state"], files: document.querySelector<HTMLElement>('[data-testid="quick-export"]')?.dataset["files"], error: document.querySelector('[data-testid="quick-export.error"]')?.textContent }) },
  );
  // The picture is the exported fin's, from one preview call after the dry run; the part's model thumbnail stands in when none can be made.
  await waitFor(page, "the flyout's picture", () => (document.querySelector<HTMLElement>('[data-testid="quick-export.picture"]')?.dataset["source"] ?? "loading") !== "loading", null, {
    diag: () => ({ source: document.querySelector<HTMLElement>('[data-testid="quick-export.picture"]')?.dataset["source"] }),
  });
  const state = await page.evaluate(readQuick, null);
  if (state.page !== "assembly") throw new Error("capture: the Assembly page is not shown");
  if (state.inspector !== "fins") throw new Error(`capture: the inspector shows ${state.inspector || "nothing"}, not fins`);
  if (state.menu.join() !== "Rename,Duplicate,Move to,Export part…,Quick export,Delete") throw new Error(`capture: the menu offers ${state.menu.join()}`);
  if (all !== "All 3") throw new Error(`capture: the instances control reads ${all}, not All 3`);
  if (state.files.join() !== "fins-1.stl,fins-2.stl,fins-3.stl") throw new Error(`capture: the flyout lists ${state.files.join(", ")}`);
  if (!state.summary.startsWith("100.0 × 84.0 × 3.0 mm")) throw new Error(`capture: the summary reads ${state.summary}`);
  if (state.format !== "stl") throw new Error(`capture: the chosen format is ${state.format}`);
  if (state.formats.length !== 5) throw new Error(`capture: ${state.formats.length} format rows`);
  if (state.primary?.state !== "choose-folder" || state.primary.disabled) throw new Error(`capture: the primary button is ${JSON.stringify(state.primary)}, not Choose folder…`);
  await settle(ctx.page);
  return { state };
}
