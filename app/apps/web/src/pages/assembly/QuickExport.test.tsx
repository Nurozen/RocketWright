// @vitest-environment jsdom
/**
 * Quick export (R7.4, mockup 10, step 7.7) over a fake sidecar: the dry run
 * it sends and what it shows from the answer, One / All N, an export error,
 * a warning, the file and folder exports, Options… and its place in the tree
 * menu. Every number on screen is the fake's `ExportOut`.
 */
import type { ExportFileRequest, schema } from "@rw/contracts";
import { DEFAULT_PANEL, partRequest } from "../fabricate/model.ts";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { RpcLike } from "../../state/rpc.ts";
import { createAppStore, type AppStore } from "../../state/store.ts";
import { ComponentTreeSlot } from "./AssemblyPage.tsx";
import { clearQuickAnswer, clearQuickPictures, QuickExport, QuickExportContext, type WriteParts } from "./QuickExport.tsx";
import { browserExportRefusal } from "../../host/browserHost.ts";
import { clearPreviews } from "../fabricate/previewFetch.ts";
import type { ExportRefusal } from "../fabricate/model.ts";
import { instanceCount, quickRequest, quickSettings, quickSummary } from "./quickExport.ts";

vi.mock("../../embed/EmbedPane.tsx", () => ({ EmbedPane: () => null }));
// No WebGPU here: a solid's picture is its name.
vi.mock("../../render/solidThumbs.ts", () => ({
  renderSolidThumbs: async (solids: readonly { name: string }[], onThumb: (name: string, url: string) => void) => {
    for (const s of solids) onThumb(s.name, `data:image/png;base64,${s.name}`);
    return solids.length;
  },
}));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const sha = (c: string) => c.repeat(64);

const COMPONENTS = [
  { id: "body", name: "Body tube", shape: { type: "body_tube" }, instances: [{}], children: [] },
  { id: "fins", name: "Fins", shape: { type: "trapezoidal_fin_set" }, instances: [{}, {}, {}], attach: { to: "body.aft" }, parent: "body", children: [] },
  { id: "ring", name: "Forward ring", shape: { type: "centering_ring" }, instances: [{}], attach: { to: "body.aft" }, parent: "body", children: [] },
] as unknown as schema.EvalComponent[];

const OPTIONS: schema.ExportOptionsUsed = { placement: "print", tolerance_mm: 0.01, tab_slots: true, slot_clearance_mm: 0, instances: "one", merge: false, include_children: false, min_wall_mm: 0.8, bed_mm: [256, 256, 256] };
const ALL_WRITABLE: schema.ExportFormatAvailability[] = ["stl", "3mf", "step", "dxf", "svg"].map((format) => ({ format: format as schema.ExportFormat, writable: true }));
const WRITABLE: schema.ExportFormat[] = ["ork", "rasp", "glb", "stl", "csv", "3mf", "step", "dxf", "svg"];

const fin = (n: number | null): schema.ExportedSolid => ({ name: n === null ? "fins" : `fins-${n}`, component_ids: ["fins"], instance: n, size_mm: [100, 84, 3], min_mm: [-50, -42, 0], max_mm: [50, 42, 3], volume_mm3: 17520, parts: 1, triangles: 28, cuts: 0, tab_slots: 0 });

/** The kit's fins as the sidecar answers `--component fins --dry-run`: one file, or one per fin with `--instances all`. */
function finsDry(all: boolean, over: Partial<schema.ExportOut> = {}): schema.ExportOut {
  const solids = all ? [1, 2, 3].map(fin) : [fin(null)];
  const files = solids.map((s, i) => ({ path: `${s.name}.stl`, bytes: 1484, sha256: sha(String(i + 1)), component_ids: ["fins"], solids: [s.name] }));
  return { path: files[0]!.path, bytes: 1484, sha256: files[0]!.sha256, dry_run: true, files, solids, options: { ...OPTIONS, instances: all ? "all" : "one" }, formats: ALL_WRITABLE, writable_formats: WRITABLE, ...over };
}

interface Call {
  params: Record<string, unknown>;
  resolve: (out: schema.ExportOut) => void;
  reject: (e: unknown) => void;
}

function fakeClient() {
  const calls: Call[] = [];
  const previews: Record<string, unknown>[] = [];
  const client = {
    call: (method: string, params: Record<string, unknown>) => {
      if (method === "export.preview") {
        previews.push(params);
        return Promise.resolve({ solids: [{ name: "fins-1" }], svg: null, coarsened: false });
      }
      if (method !== "export.file") return Promise.resolve({ projects: [] });
      return new Promise((resolve, reject) => calls.push({ params, resolve, reject }));
    },
  } as unknown as RpcLike;
  return { client, calls, previews };
}

function kitStore(): AppStore {
  const store = createAppStore({ loadWasm: async () => ({ coreVersion: () => "0.0.0-test" }) as never });
  store.setState((s) => ({ ...s, project: { ...s.project, projectId: "p", connection: "open", snapshot: { evaluated: { model_hash: "h1", components: COMPONENTS } } as never } }));
  return store;
}

let root: Root | null = null;
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
  document.body.replaceChildren();
  clearQuickAnswer();
  clearQuickPictures();
  clearPreviews();
});

async function mount(store: AppStore, client: RpcLike | null, writeParts: WriteParts | null, id = "fins", refusal: ExportRefusal | null = null) {
  const host = document.createElement("div");
  document.body.append(host);
  await act(async () => {
    root = createRoot(host);
    root.render(
      <QuickExportContext.Provider value={{ client, writeParts, refusal }}>
        <QuickExport store={store} id={id} />
      </QuickExportContext.Provider>,
    );
  });
}

const q = (id: string) => document.querySelector<HTMLElement>(`[data-testid="${id}"]`);
const flyout = () => q("quick-export")!;
const summaryLines = () => [...document.querySelectorAll<HTMLElement>('[data-testid="quick-export.summary.line"]')].map((l) => l.textContent);
const files = () => [...document.querySelectorAll<HTMLElement>('[data-testid="quick-export.file"]')].map((f) => f.dataset["file"]);
const primary = () => q("quick-export.choose-folder") as HTMLButtonElement;
const click = (id: string) => act(async () => q(id)!.click());
const answer = (call: Call | undefined, out: schema.ExportOut) => act(async () => call!.resolve(out));

describe("the Quick export flyout", () => {
  it("dry-runs the part with the defaults and shows only the answer", async () => {
    const { client, calls } = fakeClient();
    await mount(kitStore(), client, async () => null);
    expect(flyout().dataset["state"]).toBe("computing");
    expect(calls.map((c) => c.params)).toEqual([{ projectId: "p", format: "stl", components: ["fins"], dry_run: true }]);
    expect(primary().disabled).toBe(true);
    await answer(calls[0], finsDry(false));
    expect(flyout().dataset["state"]).toBe("ready");
    expect(flyout().dataset["component"]).toBe("fins");
    expect(summaryLines()).toEqual(["100.0 × 84.0 × 3.0 mm", "17,520.0 mm³"]);
    expect(flyout().textContent).toContain("Print orientation · Tolerance 0.01 mm");
    expect(files()).toEqual(["fins.stl"]);
    expect(q("quick-export.instances")!.dataset["value"]).toBe("one");
    expect(q("quick-export.format.stl")!.getAttribute("aria-checked")).toBe("true");
    expect(primary().textContent).toBe("Export…");
    expect(primary().dataset["state"]).toBe("export");
    expect(primary().disabled).toBe(false);
  });

  it("All 3 asks again for every fin and lists the three numbered files", async () => {
    const { client, calls } = fakeClient();
    await mount(kitStore(), client, async () => null);
    await answer(calls[0], finsDry(false));
    expect(q("quick-export.instances.all")!.textContent).toBe("All 3");
    await click("quick-export.instances.all");
    expect(calls[1]!.params).toEqual({ projectId: "p", format: "stl", components: ["fins"], instances: "all", dry_run: true });
    // The last answer stays up, marked as being worked out again.
    expect(flyout().dataset["state"]).toBe("computing");
    expect(files()).toEqual(["fins.stl"]);
    await answer(calls[1], finsDry(true));
    expect(flyout().dataset["state"]).toBe("ready");
    expect(q("quick-export.instances")!.dataset["value"]).toBe("all");
    // Size on one line, volume on the next: no separator is left hanging at a line's end.
    expect(summaryLines()).toEqual(["100.0 × 84.0 × 3.0 mm", "17,520.0 mm³ each"]);
    expect(q("quick-export.summary")!.textContent).not.toContain("·");
    expect(files()).toEqual(["fins-1.stl", "fins-2.stl", "fins-3.stl"]);
    expect(primary().textContent).toBe("Choose folder…");
    expect(primary().dataset["state"]).toBe("choose-folder");
  });

  it("shows an export error in the error colour and disables the button", async () => {
    const { client, calls } = fakeClient();
    await mount(kitStore(), client, async () => null, "ring");
    await act(async () => calls[0]!.reject(new Error("Forward ring cannot be exported: the solid check failed.")));
    expect(flyout().dataset["state"]).toBe("error");
    expect(q("quick-export.error")!.dataset["tone"]).toBe("danger");
    expect(q("quick-export.error")!.textContent).toContain("the solid check failed");
    expect(primary().disabled).toBe(true);
    expect(primary().dataset["state"]).toBe("disabled");
    // A part placed once has no instances to choose.
    expect(q("quick-export.instances")).toBeNull();
  });

  it("names a warning and still exports (Export anyway…)", async () => {
    const { client, calls } = fakeClient();
    await mount(kitStore(), client, async () => null);
    await answer(calls[0], finsDry(false, { diagnostics: [{ code: "RW-W300", severity: "warning", message: "`fins`: fin thickness 0.6 mm is under the minimum wall of 0.8 mm", hint: "thicken it if your printer needs it; pass min_wall to set the limit (0 turns the check off)" }] }));
    expect(flyout().dataset["state"]).toBe("ready");
    expect(flyout().dataset["warnings"]).toBe("1");
    // The same words as Fabricate's banner: the part by name, the number, the remedy; never the engine's ids or flags.
    expect(q("quick-export.warning")!.textContent).toBe("Fins may be too thin to print. Its fin thickness is 0.6 mm, under the 0.8 mm minimum wall. Thicken it in the model, or set Minimum wall under Advanced (0 turns the check off).");
    expect(q("quick-export.warning")!.dataset["code"]).toBe("RW-W300");
    expect(q("quick-export.warning.lead")!.textContent).toBe("Fins may be too thin to print.");
    expect(primary().textContent).toBe("Export anyway…");
    expect(primary().disabled).toBe(false);
  });

  it("disables a format the part cannot take and says why", async () => {
    const { client, calls } = fakeClient();
    await mount(kitStore(), client, async () => null);
    const formats: schema.ExportFormatAvailability[] = ALL_WRITABLE.map((f) => (f.format === "step" ? { format: "step", writable: false, reason: "This build cannot write STEP" } : f));
    await answer(calls[0], finsDry(false, { formats, writable_formats: WRITABLE.filter((f) => f !== "step") }));
    expect(q("quick-export.format.step")!.dataset["state"]).toBe("disabled");
    expect(q("quick-export.format.step")!.title).toBe("This build cannot write STEP");
    expect(q("quick-export.format.reason")!.textContent).toBe("This build cannot write STEP.");
    await click("quick-export.format.step");
    expect(calls).toHaveLength(1);
    expect(q("quick-export.format.dxf")!.textContent).toContain("Cutting outline (DXF)");
    await click("quick-export.format.3mf");
    expect(calls[1]!.params).toMatchObject({ format: "3mf", components: ["fins"], dry_run: true });
  });

  it("writes one file through the save dialog, as a file, and announces it", async () => {
    const { client, calls } = fakeClient();
    const writeParts = vi.fn<WriteParts>(async () => null);
    await mount(kitStore(), client, writeParts);
    await answer(calls[0], finsDry(false));
    await act(async () => primary().click());
    expect(writeParts).toHaveBeenCalledTimes(1);
    const [request, opts] = writeParts.mock.calls[0]!;
    expect(request).toEqual({ projectId: "p", format: "stl", components: ["fins"], fileNames: ["fins.stl"], defaultName: "fins.stl" } satisfies ExportFileRequest);
    expect(opts).toEqual({ notice: true });
    // The write is the real export, never a dry run.
    expect(calls).toHaveLength(1);
  });

  it("writes every fin into a chosen folder", async () => {
    const { client, calls } = fakeClient();
    const writeParts = vi.fn<WriteParts>(async () => null);
    await mount(kitStore(), client, writeParts);
    await answer(calls[0], finsDry(false));
    await click("quick-export.instances.all");
    await answer(calls[1], finsDry(true));
    await act(async () => primary().click());
    expect(writeParts.mock.calls[0]![0]).toEqual({ projectId: "p", format: "stl", components: ["fins"], instances: "all", fileNames: ["fins-1.stl", "fins-2.stl", "fins-3.stl"], defaultName: "fins-1.stl" });
  });

  it("binds the write to the dry run on screen (finding A3), and on a refused write opens Fabricate on the part with a fresh dry run and says why", async () => {
    const { client, calls } = fakeClient();
    const store = kitStore();
    const approval = { model_hash: "e".repeat(64), files: ["fins-1.stl", "fins-2.stl", "fins-3.stl"], options_digest: "d".repeat(64) };
    const writeParts = vi.fn<WriteParts>(async () => ({ canceled: true, conflict: "the model changed after this export was approved; nothing written" }));
    // Options left over from an earlier Fabricate session must not reach the request Fabricate shows.
    store.getState().fabricate.setPanel({ includeChildren: true, placement: "design", merge: true, bed: ["300", "300", "300"] });
    await mount(store, client, writeParts);
    await answer(calls[0], finsDry(false));
    await click("quick-export.instances.all");
    await answer(calls[1], finsDry(true, { approval }));
    await act(async () => primary().click());
    await act(async () => new Promise((r) => setTimeout(r, 0)));
    expect(writeParts).toHaveBeenCalledOnce();
    expect(writeParts.mock.calls[0]![0].approved).toEqual(approval);
    // Nothing written, nothing retried: Fabricate shows the part with the flyout's choices, the message, and a dry run to come.
    expect(store.getState().ui.page).toBe("fabricate");
    const fab = store.getState().fabricate;
    expect(fab.components).toEqual(["fins"]);
    expect(fab.panel).toEqual({ ...DEFAULT_PANEL, format: "stl", instances: "all" });
    expect(partRequest(fab.components, fab.panel)).toEqual(quickRequest("fins", { format: "stl", instances: "all" }));
    expect(fab.conflict).toContain("nothing was written");
    expect(fab.dry.status).toBe("computing");
    expect(fab.redo).toBe(1);
  });

  it("a write that went through, or a cancelled dialog, leaves the page alone", async () => {
    for (const result of [{ canceled: true as const }, null]) {
      const { client, calls } = fakeClient();
      const store = kitStore();
      await mount(store, client, async () => result);
      await answer(calls[0], finsDry(false));
      await act(async () => primary().click());
      await act(async () => new Promise((r) => setTimeout(r, 0)));
      expect(store.getState().ui.page).not.toBe("fabricate");
      expect(store.getState().fabricate.conflict).toBeNull();
      await act(async () => root?.unmount());
      root = null;
      clearQuickAnswer();
    }
  });

  it("cannot write without the window's writer, and says so", async () => {
    const { client, calls } = fakeClient();
    await mount(kitStore(), client, null);
    await answer(calls[0], finsDry(false));
    expect(primary().disabled).toBe(true);
    expect(primary().title).toBe("This build cannot write files.");
  });

  it("Options… opens Fabricate on exactly the flyout's request, whatever the panel held before", async () => {
    const { client, calls } = fakeClient();
    const store = kitStore();
    store.getState().fabricate.setPanel({ includeChildren: true, placement: "design", tolerance: "0.05", tabSlots: false, minWall: "2", format: "3mf" });
    await mount(store, client, async () => null);
    await answer(calls[0], finsDry(false));
    await click("quick-export.instances.all");
    await click("quick-export.options");
    expect(store.getState().ui.page).toBe("fabricate");
    expect(store.getState().fabricate.components).toEqual(["fins"]);
    const fab = store.getState().fabricate;
    expect(fab.panel).toEqual({ ...DEFAULT_PANEL, format: "stl", instances: "all" });
    expect(partRequest(fab.components, fab.panel)).toEqual(quickRequest("fins", { format: "stl", instances: "all" }));
  });

  it("shows the last answer at once when opened again on the same model", async () => {
    const { client, calls } = fakeClient();
    const store = kitStore();
    await mount(store, client, async () => null);
    await answer(calls[0], finsDry(false));
    await act(async () => root?.unmount());
    root = null;
    await mount(store, client, async () => null);
    expect(flyout().dataset["state"]).toBe("ready");
    expect(calls).toHaveLength(1);
  });
});

describe("Quick export in the tree menu", () => {
  it("opens the flyout beside the Fins row's menu", async () => {
    const { client, calls } = fakeClient();
    const store = kitStore();
    const host = document.createElement("div");
    document.body.append(host);
    await act(async () => {
      root = createRoot(host);
      root.render(
        <QuickExportContext.Provider value={{ client, writeParts: async () => null }}>
          <ComponentTreeSlot store={store} />
        </QuickExportContext.Provider>,
      );
    });
    const row = document.querySelector<HTMLElement>('[role="treeitem"][data-part="fins"]')!;
    act(() => void row.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 40, clientY: 80, button: 2 })));
    const item = q("tree.context-menu.quick-export")!;
    expect(item.getAttribute("aria-haspopup")).toBe("dialog");
    await act(async () => item.click());
    expect(item.getAttribute("aria-expanded")).toBe("true");
    expect(q("tree.context-menu.quick-export.panel")!.contains(flyout())).toBe(true);
    await answer(calls[0], finsDry(false));
    // A press inside the flyout keeps the menu open.
    await click("quick-export.instances.all");
    expect(q("tree.context-menu.list")).not.toBeNull();
    expect(calls[1]!.params).toMatchObject({ instances: "all" });
  });
});

describe("its picture", () => {
  it("is one fin's, from one preview asked after the dry run and not again for another choice", async () => {
    const { client, calls, previews } = fakeClient();
    await mount(kitStore(), client, async () => null);
    expect(previews).toEqual([]);
    expect(q("quick-export.picture")!.dataset["source"]).toBe("loading");
    await answer(calls[0], finsDry(false));
    await act(async () => void (await new Promise((r) => setTimeout(r, 0))));
    expect(previews).toEqual([{ projectId: "p", format: "stl", components: ["fins"], instances: "one" }]);
    expect(q("quick-export.picture")!.dataset["source"]).toBe("solid");
    expect(q("quick-export.thumbnail")!.querySelector("img")!.getAttribute("src")).toBe("data:image/png;base64,fins-1");
    await click("quick-export.instances.all");
    await answer(calls[1], finsDry(true));
    await click("quick-export.format.3mf");
    await act(async () => void (await new Promise((r) => setTimeout(r, 0))));
    expect(previews).toHaveLength(1);
  });
});

describe("in a browser", () => {
  it("starts a fin set on one fin, keeps All and STEP off with the reason, and refuses several files", async () => {
    const { client, calls } = fakeClient();
    await mount(kitStore(), client, async () => null, "fins", browserExportRefusal);
    expect(calls[0]!.params).toMatchObject({ instances: "one" });
    await answer(calls[0], finsDry(false));
    expect(q("quick-export.instances")!.dataset["value"]).toBe("one");
    const all = q("quick-export.instances.all") as HTMLButtonElement;
    expect(all.disabled).toBe(true);
    expect(all.title).toContain("a browser exports one file at a time");
    expect(q("quick-export.format.step")!.dataset["state"]).toBe("disabled");
    expect(q("quick-export.format.step")!.title).toContain("STEP export needs the desktop app");
    expect(primary().disabled).toBe(false);
    expect(q("quick-export.refused")).toBeNull();
  });

  it("disables the button and says why when the part writes several files", async () => {
    const { client, calls } = fakeClient();
    await mount(kitStore(), client, async () => null, "fins", (format, names) => (names !== undefined && names.length > 1 ? "One file at a time." : null));
    await answer(calls[0], finsDry(true));
    expect(primary().disabled).toBe(true);
    expect(q("quick-export.refused")!.textContent).toBe("One file at a time.");
  });
});

describe("its bed line", () => {
  const fitTones = () => [...q("quick-export.fit")!.querySelectorAll<HTMLElement>(".rw-fit-part")].map((p) => [p.dataset.tone, p.textContent]);

  it("says the part fits in the good tone", async () => {
    const { client, calls } = fakeClient();
    await mount(kitStore(), client, async () => null);
    await answer(calls[0], finsDry(false));
    expect(q("quick-export.fit")!.dataset.fits).toBe("true");
    expect(fitTones()).toEqual([["good", "Fits the 256 × 256 × 256 mm bed"]]);
  });

  it("keeps a size that fits in the good tone beside loose pieces in the warning tone", async () => {
    const { client, calls } = fakeClient();
    await mount(kitStore(), client, async () => null);
    await answer(calls[0], finsDry(false, { solids: [{ ...fin(null), parts: 2 }] }));
    expect(q("quick-export.fit")!.dataset.fits).toBe("partial");
    expect(q("quick-export.fit")!.textContent).toBe("Size fits the 256 × 256 × 256 mm bed · 2 separate pieces");
    expect(fitTones()).toEqual([
      ["good", "Size fits the 256 × 256 × 256 mm bed"],
      ["warning", "2 separate pieces"],
    ]);
  });
});

describe("its words", () => {
  it("reads sizes and defaults from the answer only", () => {
    expect(quickSummary(null)).toBeNull();
    expect(quickSummary(finsDry(true))).toEqual(["100.0 × 84.0 × 3.0 mm", "17,520.0 mm³ each"]);
    const mixed = finsDry(true);
    mixed.solids![2] = { ...mixed.solids![2]!, size_mm: [90, 84, 3], volume_mm3: 1000 };
    expect(quickSummary(mixed)).toEqual(["3 solids", "36,040.0 mm³ in all"]);
    expect(quickSummary(finsDry(false, { path: "fins.dxf" }))).toEqual(["100.0 × 84.0 mm", "17,520.0 mm³"]);
    expect(quickSettings(finsDry(false, { options: { ...OPTIONS, placement: "design", tolerance_mm: 0.05 } }))).toBe("Design position · Tolerance 0.05 mm");
    expect(instanceCount(COMPONENTS[1] as never)).toBe(3);
    expect(instanceCount(undefined)).toBe(1);
  });
});
