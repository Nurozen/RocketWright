// @vitest-environment jsdom
/**
 * The Fabricate page and Export parts panel (R7.4, step 7.6) over a fake
 * sidecar: no request without a component, an export error disabling the
 * button, warnings reading Export anyway…, the latest-wins dry run, and the
 * result once written. Every number on screen is the fake's `ExportOut`.
 */
import { encodePreviewSolid, type ExportFileRequest, type ExportFileResult, type schema } from "@rw/contracts";
import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { RpcLike } from "../../state/rpc.ts";
import { createAppStore, type AppStore } from "../../state/store.ts";
import { ExportPartsBody, ExportPartsFooter, type ExportParts } from "./ExportPartsPanel.tsx";
import { FabricatePage } from "./FabricatePage.tsx";
import type { FabricatePreviewProps } from "./FabricatePage.tsx";
import { usePreviewRequest } from "./previewFetch.ts";
import { kitDry, KIT_COMPONENTS, ringsMerged } from "./fixtures.ts";
import { browserExportRefusal } from "../../host/browserHost.ts";
import type { ExportRefusal } from "./model.ts";
import { clearRowThumbs } from "./rowThumbs.ts";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

interface Call {
  params: Record<string, unknown>;
  resolve: (out: schema.ExportOut) => void;
  reject: (e: unknown) => void;
}

/** A client whose `export.file` answers only when the test says so; `export.preview` answers at once with `preview` (the kit's ten solids, one triangle each). */
function fakeClient() {
  const calls: Call[] = [];
  const previews: Record<string, unknown>[] = [];
  const client = {
    hello: { coreVersion: "0.0.0-test" },
    on: () => () => undefined,
    onClose: () => () => undefined,
    close: () => undefined,
    call: (method: string, params: Record<string, unknown>) => {
      if (method === "export.preview") {
        previews.push(params);
        return Promise.resolve({ solids: ["body", "fins", "ring_fwd"].map((n) => encodePreviewSolid(n, [0, 0, 0, 1, 0, 0, 0, 1, 0], [0, 1, 2])), svg: null, coarsened: false });
      }
      if (method !== "export.file") return Promise.resolve({});
      return new Promise((resolve, reject) => calls.push({ params, resolve, reject }));
    },
  } as unknown as RpcLike;
  return { client, calls, previews };
}

function storeWithKit(): AppStore {
  const store = createAppStore({ loadWasm: async () => ({ coreVersion: () => "0.0.0-test" }) as never });
  store.setState((s) => ({
    ...s,
    project: { ...s.project, projectId: "p", connection: "open", snapshot: { evaluated: { model_hash: "h1", components: KIT_COMPONENTS } } as never },
  }));
  return store;
}

let root: Root | null = null;
afterEach(async () => {
  await act(async () => root?.unmount());
  root = null;
  document.body.replaceChildren();
  clearRowThumbs();
});

async function mount(store: AppStore, client: RpcLike, exportParts: ExportParts = async () => null, refusal: ExportRefusal | null = null, renderPreview?: (p: FabricatePreviewProps) => ReactNode) {
  const host = document.createElement("div");
  document.body.append(host);
  await act(async () => {
    root = createRoot(host);
    root.render(
      <>
        <FabricatePage store={store} client={client} showInFolder={async () => undefined} renderPreview={renderPreview} />
        <div data-testid="panel">
          <ExportPartsBody store={store} client={client} refusal={refusal} />
          <ExportPartsFooter store={store} exportParts={exportParts} refusal={refusal} />
        </div>
      </>,
    );
  });
}

/** The page and the panel, with the page replaceable as History Compare replaces it; returns the switch. */
async function mountReplaceable(store: AppStore, client: RpcLike, exportParts: ExportParts): Promise<(page: boolean) => Promise<void>> {
  const host = document.createElement("div");
  document.body.append(host);
  const render = (page: boolean) =>
    root!.render(
      <>
        {page ? <FabricatePage store={store} client={client} showInFolder={async () => undefined} /> : <div data-testid="compare-page" />}
        <div data-testid="panel">
          <ExportPartsBody store={store} client={client} />
          <ExportPartsFooter store={store} exportParts={exportParts} />
        </div>
      </>,
    );
  await act(async () => {
    root = createRoot(host);
    render(true);
  });
  return (page) => act(async () => render(page));
}

const q = (id: string) => document.querySelector<HTMLElement>(`[data-testid="${id}"]`);
const qa = (id: string) => [...document.querySelectorAll<HTMLElement>(`[data-testid="${id}"]`)];
const button = () => q("fabricate.export") as HTMLButtonElement;
/** Each phrase of a bed verdict with its tone. */
const tones = (el: HTMLElement) => [...el.querySelectorAll<HTMLElement>(".rw-fit-part")].map((p) => [p.dataset.tone, p.textContent]);
const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));

describe("with no component chosen", () => {
  it("sends no request, says to pick parts in the tree, and disables the button", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    await mount(store, client);
    await settle();
    expect(calls).toEqual([]);
    expect(q("fabricate-page")?.dataset.state).toBe("idle");
    expect(button().disabled).toBe(true);
    expect(button().dataset.state).toBe("disabled");
    expect(q("fabricate.components")?.textContent).toContain("Pick parts in the tree to export them.");
    expect(q("fabricate.summary")?.dataset.state).toBe("idle");
  });
});

describe("a chosen part", () => {
  it("is shown as the dry run answers it: rows, skipped note, formats, and Choose folder…", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    store.getState().fabricate.setPanel({ includeChildren: true });
    await mount(store, client);
    expect(calls).toHaveLength(1);
    expect(calls[0]!.params).toEqual({ projectId: "p", format: "stl", components: ["body"], include_children: true, dry_run: true });
    expect(q("fabricate-page")?.dataset.state).toBe("computing");
    await act(async () => calls[0]!.resolve(kitDry()));
    expect(q("fabricate-page")?.dataset.state).toBe("ready");
    const rows = qa("fabricate.files.row");
    expect(rows.map((r) => [r.dataset.file, r.dataset.status, r.dataset.bytes])).toEqual([
      ["body.stl", "ready", "66684"],
      ["fins.stl", "ready", "1484"],
      ["ring_fwd.stl", "ready", "103884"],
    ]);
    expect(rows[0]!.textContent).toContain("98.0 × 98.0 × 240.0");
    expect(rows[0]!.textContent).toContain("143,645.5");
    expect(q("fabricate.files")?.dataset.state).toBe("ready");
    expect(q("fabricate.subtitle")?.textContent).toBe("Body tube and children · 3 STL files");
    expect(q("fabricate.skipped-note")?.dataset.ids).toBe("chute");
    expect(q("fabricate.skipped-note")?.textContent).toContain("Skipped Parachute · A parachute has no solid to export.");
    expect(q("fabricate.format.step")?.dataset.state).toBe("disabled");
    expect(q("fabricate.format.step")?.title).toBe("This build cannot write STEP");
    expect(q("fabricate.format.stl")?.getAttribute("aria-checked")).toBe("true");
    // Defaults shown are the sidecar's.
    expect((q("fabricate.tolerance") as HTMLInputElement).value).toBe("0.01");
    expect(q("fabricate.placement")?.dataset.value).toBe("print");
    expect(q("fabricate.instances")?.dataset.value).toBe("one");
    expect(q("fabricate.summary")?.dataset.files).toBe("3");
    expect(button().disabled).toBe(false);
    expect(button().dataset.state).toBe("choose-folder");
    expect(button().textContent).toBe("Choose folder…");
  });

  it("an export error is a banner in the error colour and disables the button", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    await mount(store, client);
    await act(async () => calls[0]!.reject(new Error("`export_file` input: \"abc\" is not a length")));
    expect(q("fabricate-page")?.dataset.state).toBe("error");
    expect(q("fabricate.error")?.dataset.tone).toBe("danger");
    expect(q("fabricate.error")?.textContent).toContain("is not a length");
    expect(qa("fabricate.files.row")).toHaveLength(0);
    expect(button().disabled).toBe(true);
    expect(button().dataset.state).toBe("disabled");
    expect(q("fabricate.summary")?.dataset.state).toBe("error");
  });

  it("warnings show as a banner under the rows and the button reads Export anyway…, still enabled", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["ring_fwd", "ring_aft"]);
    store.getState().fabricate.setPanel({ merge: true });
    await mount(store, client);
    await act(async () => calls[0]!.resolve(ringsMerged()));
    expect(q("fabricate-page")?.dataset.state).toBe("warning");
    expect(q("page.title")?.textContent).toBe("Merged preview");
    expect(q("fabricate.warning")?.dataset.code).toBe("RW-W302");
    // In the product's voice, the rings named as the chips name them, with the remedy (mockup 08).
    expect(q("fabricate.warning.lead")?.textContent).toBe("Forward ring and Aft ring don't touch.");
    expect(q("fabricate.warning")?.textContent).toBe("Forward ring and Aft ring don't touch. The file will hold 2 separate pieces. Turn off Merge to write one file each.");
    expect(q("fabricate.warning")?.textContent).not.toContain("ring_fwd");
    expect(q("fabricate.summary.warning")?.title).toBe(q("fabricate.warning")?.textContent);
    expect(qa("fabricate.files.row").map((r) => r.dataset.status)).toEqual(["loose"]);
    expect(q("fabricate.summary")?.textContent).toContain("1 warning · Loose parts");
    // The count agrees with the warning: one file, never "1 solid ready" over two loose parts.
    expect(q("fabricate.summary.count")?.textContent).toBe("1 file");
    expect(q("fabricate.summary.count")?.dataset.tone).toBe("warning");
    expect(q("fabricate.summary")?.textContent).not.toContain("ready");
    expect(q("fabricate.summary.file")?.textContent).toContain("Forward ring + Aft ring · 2 loose parts");
    expect(button().disabled).toBe(false);
    expect(button().dataset.state).toBe("export-anyway");
    expect(button().textContent).toBe("Export anyway…");
    // No fin set among the rings: no instance or slot options.
    expect(q("fabricate.instances")).toBeNull();
    expect(q("fabricate.tab-slots")).toBeNull();
  });

  it("under a preview, one ready file is the panel's card alone; a Loose file or several keep their rows", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["ring_fwd"]);
    store.getState().fabricate.setView("preview");
    await mount(store, client);
    const one = kitDry({ files: [kitDry().files![2]!], solids: [kitDry().solids![2]!], path: "ring_fwd.stl", skipped_reasons: [] });
    await act(async () => calls[0]!.resolve(one));
    expect(q("fabricate-page")?.dataset.view).toBe("preview");
    expect(q("fabricate.files")).toBeNull();
    // What the table said is on the card, readable by the bar tooling.
    const card = q("fabricate.summary.file")!;
    expect([card.dataset.file, card.dataset.status, card.dataset.bytes, card.dataset.component, card.dataset.size]).toEqual(["ring_fwd.stl", "ready", "103884", "ring_fwd", "94.0 × 94.0 × 6.0"]);
    // Files view still lists it.
    await act(async () => store.getState().fabricate.setView("files"));
    expect(qa("fabricate.files.row")).toHaveLength(1);
    // Several files under the preview keep the table.
    await act(async () => store.getState().fabricate.setView("preview"));
    await act(async () => store.getState().fabricate.setPanel({ includeChildren: true }));
    await act(async () => calls[1]!.resolve(kitDry()));
    expect(qa("fabricate.files.row")).toHaveLength(3);
  });

  it("a merged file with loose parts keeps its row under the preview, as mockup 08", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["ring_fwd", "ring_aft"]);
    store.getState().fabricate.setPanel({ merge: true });
    store.getState().fabricate.setView("preview");
    await mount(store, client);
    await act(async () => calls[0]!.resolve(ringsMerged()));
    expect(qa("fabricate.files.row").map((r) => r.dataset.status)).toEqual(["loose"]);
  });

  it("an outline has no placement to choose: Drawing scale 1:1 · Millimetres stands in its place", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["ring_fwd"]);
    store.getState().fabricate.setPanel({ format: "dxf" });
    await mount(store, client);
    await act(async () => calls[0]!.resolve(kitDry({ path: "ring_fwd.dxf", files: [{ path: "ring_fwd.dxf", bytes: 900, sha256: "0".repeat(64), component_ids: ["ring_fwd"], solids: ["ring_fwd"] }], solids: [kitDry().solids![2]!] })));
    expect(q("fabricate.placement")).toBeNull();
    expect(q("fabricate.drawing-scale")?.textContent).toBe("Drawing scale1:1 · Millimetres");
    expect(q("fabricate.tolerance")).not.toBeNull();
    await act(async () => store.getState().fabricate.setPanel({ format: "stl" }));
    expect(q("fabricate.placement")).not.toBeNull();
    expect(q("fabricate.drawing-scale")).toBeNull();
  });

  it("changes while a dry run is out send only the latest state, once it returns", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    await mount(store, client);
    await act(async () => store.getState().fabricate.setPanel({ includeChildren: true }));
    await act(async () => store.getState().fabricate.setPanel({ format: "3mf" }));
    expect(calls).toHaveLength(1);
    await act(async () => calls[0]!.resolve(kitDry({ files: [] })));
    // The first answer no longer matches the panel: not shown, and the latest goes.
    expect(q("fabricate-page")?.dataset.state).toBe("computing");
    expect(calls).toHaveLength(2);
    expect(calls[1]!.params).toMatchObject({ format: "3mf", include_children: true, dry_run: true });
    await act(async () => calls[1]!.resolve(kitDry()));
    expect(q("fabricate-page")?.dataset.state).toBe("ready");
    expect(qa("fabricate.files.row")).toHaveLength(3);
  });

  it("asks one preview for the rows' thumbnails once the dry run answers, and not again for a format with the same solids", async () => {
    const store = storeWithKit();
    const { client, calls, previews } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    store.getState().fabricate.setPanel({ includeChildren: true, format: "step" });
    await mount(store, client);
    expect(previews).toEqual([]);
    await act(async () => calls[0]!.resolve(kitDry()));
    await settle();
    expect(previews).toEqual([{ projectId: "p", format: "stl", components: ["body"], include_children: true }]);
    await act(async () => store.getState().fabricate.setPanel({ format: "stl" }));
    await act(async () => calls[1]!.resolve(kitDry()));
    await settle();
    expect(previews).toHaveLength(1);
    // No WebGPU here: the rows keep the model's thumbnails, and the call is still measured.
    const table = q("fabricate.files");
    expect(table?.dataset.thumbs).toBe("fallback");
    expect(Number(table?.dataset.previewBytes)).toBeGreaterThan(0);
    expect(table?.dataset.previewTriangles).toBe("3");
    expect(qa("fabricate.files.thumb").every((t) => t.dataset.source !== "solid")).toBe(true);
  });

  it("serves the 3D preview and the thumbnails from one call, and a bed or wall change refetches no mesh", async () => {
    const store = storeWithKit();
    const { client, calls, previews } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    store.getState().fabricate.setPanel({ includeChildren: true, format: "3mf" });
    store.getState().fabricate.setView("preview");
    const Probe = ({ store: s, client: c }: FabricatePreviewProps) => {
      const req = usePreviewRequest(s, c);
      return <div data-testid="probe" data-phase={req.phase} />;
    };
    await mount(store, client, undefined, null, (p) => <Probe {...p} />);
    await act(async () => calls[0]!.resolve(kitDry()));
    await settle();
    // 3MF keeps its bed layout; the rows' pictures are of the same answer.
    expect(previews).toEqual([{ projectId: "p", format: "3mf", components: ["body"], include_children: true }]);
    expect(q("probe")?.dataset.phase).toBe("ready");
    expect(q("fabricate.files")?.dataset.previewTriangles).toBe("3");
    // The bed and the thinnest wall judge the solids, never shape them.
    await act(async () => store.getState().fabricate.setPanel({ bed: ["180", "180", "180"], minWall: "1.2" }));
    expect(q("probe")?.dataset.phase).toBe("ready");
    await act(async () => calls.at(-1)!.resolve(kitDry()));
    await settle();
    expect(previews).toHaveLength(1);
    expect(calls.at(-1)!.params).toMatchObject({ bed: ["180 mm", "180 mm", "180 mm"], min_wall: "1.2 mm" });
    // A change that does shape them asks once, for both.
    await act(async () => store.getState().fabricate.setPanel({ format: "stl" }));
    await act(async () => calls.at(-1)!.resolve(kitDry()));
    await settle();
    expect(previews).toHaveLength(2);
    expect(previews[1]).toMatchObject({ format: "stl" });
  });

  it("a model change asks again", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    await mount(store, client);
    await act(async () => calls[0]!.resolve(kitDry()));
    await act(async () => store.setState((s) => ({ ...s, project: { ...s.project, snapshot: { evaluated: { model_hash: "h2", components: KIT_COMPONENTS } } as never } })));
    expect(calls).toHaveLength(2);
  });
});

describe("the summary's file card", () => {
  it("a STEP file states its faces by surface type in words", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    store.getState().fabricate.setPanel({ format: "step" });
    await mount(store, client);
    const one = kitDry();
    const solid = { ...one.solids![0]!, faces: 7, faces_by_surface: { cylinder: 2, plane: 3, revolution: 2 } };
    await act(async () => calls[0]!.resolve({ ...one, path: "body.step", skipped: [], skipped_reasons: [], files: [{ ...one.files![0]!, path: "body.step" }], solids: [solid] }));
    expect(q("fabricate.summary.count")?.textContent).toBe("1 file");
    expect(q("fabricate.summary.surfaces")?.textContent).toBe("3 planes, 2 cylinders, 2 revolved");
    expect(q("fabricate.summary.file")?.textContent).toContain("Body tube · 1 connected solid · 7 faces");
    expect(q("fabricate.summary.file")?.textContent).toContain("Size (X × Y × Z)");
  });

  it("a DXF file gives its size as X × Y and its outline and holes", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["ring_fwd"]);
    store.getState().fabricate.setPanel({ format: "dxf" });
    await mount(store, client);
    const one = kitDry();
    const entities = [
      { layer: "OUTLINE", kind: "CIRCLE", count: 1 },
      { layer: "HOLES", kind: "CIRCLE", count: 4 },
    ];
    await act(async () => calls[0]!.resolve({ ...one, path: "ring_fwd.dxf", skipped: [], skipped_reasons: [], files: [{ ...one.files![2]!, path: "ring_fwd.dxf", entities }], solids: [one.solids![2]!] }));
    const card = q("fabricate.summary.file")!;
    expect(card.textContent).toContain("Forward ring · 1 outline, 4 holes");
    expect(card.textContent).toContain("Size (X × Y)94.0 × 94.0 mm");
    expect(card.textContent).toContain("OUTLINE1 circle");
    expect(card.textContent).toContain("HOLES4 circles");
    expect(card.textContent).not.toContain("connected solid");
  });
});

describe("in a browser", () => {
  it("STEP is disabled with the reason, and an export of several files is refused before the save", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    store.getState().fabricate.setPanel({ includeChildren: true });
    await mount(store, client, async () => null, browserExportRefusal);
    await act(async () => calls[0]!.resolve(kitDry({ formats: kitDry().formats!.map((f) => (f.format === "step" ? { format: "step", writable: true } : f)), writable_formats: [] })));
    expect(q("fabricate.format.step")?.dataset.state).toBe("disabled");
    expect(q("fabricate.format.step")?.title).toContain("STEP export needs the desktop app");
    expect(q("fabricate.format.stl")?.dataset.state).toBe("enabled");
    expect(button().disabled).toBe(true);
    expect(button().title).toContain("a browser exports one file at a time");
    expect(q("fabricate.summary.refused")?.textContent).toContain("writes 3 files");
  });
});

describe("exporting", () => {
  it("hands main the dry run's file names, then shows Written rows, the folder and the result", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    store.getState().fabricate.setPanel({ includeChildren: true });
    const asked: ExportFileRequest[] = [];
    const written = kitDry({ dry_run: false });
    const exportParts = vi.fn<ExportParts>(async (r: ExportFileRequest): Promise<ExportFileResult> => {
      asked.push(r);
      return { canceled: false, out: written, written: ["/x/kit-stl/body.stl", "/x/kit-stl/fins.stl", "/x/kit-stl/ring_fwd.stl"] };
    });
    await mount(store, client, exportParts);
    await act(async () => calls[0]!.resolve(kitDry()));
    await act(async () => button().click());
    await settle();
    expect(asked).toEqual([{ projectId: "p", format: "stl", components: ["body"], include_children: true, fileNames: ["body.stl", "fins.stl", "ring_fwd.stl"], defaultName: "body.stl" }]);
    expect(q("fabricate-page")?.dataset.state).toBe("written");
    expect(q("page.title")?.textContent).toBe("3 files written");
    expect(q("fabricate.files")?.dataset.state).toBe("written");
    expect(qa("fabricate.files.row").every((r) => r.dataset.status === "written")).toBe(true);
    expect(q("fabricate.result.folder")?.dataset.path).toBe("/x/kit-stl");
    expect(q("fabricate.result.show-in-folder")).not.toBeNull();
    const result = q("fabricate.result")!;
    expect([result.dataset.state, result.dataset.files, result.dataset.skipped, result.dataset.approximated]).toEqual(["written", "3", "1", "0"]);
    expect(q("fabricate.result.skipped")?.dataset.id).toBe("chute");
    expect(q("fabricate.result.settings")?.textContent).toContain("Print orientation · Tolerance 0.01 mm");
    // Export again… returns to the panel.
    await act(async () => q("fabricate.export-again")!.click());
    expect(q("fabricate.result")).toBeNull();
    expect(button()).not.toBeNull();
  });

  it("a cancelled save dialog leaves the panel as it was", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    await mount(store, client, async () => ({ canceled: true }));
    await act(async () => calls[0]!.resolve(kitDry()));
    await act(async () => button().click());
    await settle();
    expect(q("fabricate-page")?.dataset.state).toBe("cancelled");
    expect(q("fabricate.result")).toBeNull();
    expect(button().disabled).toBe(false);
  });
});

describe("a write bound to the dry run the person approved (finding A3)", () => {
  const APPROVAL = { model_hash: "e".repeat(64), files: ["body.stl", "fins.stl", "ring_fwd.stl"], options_digest: "d".repeat(64) };

  it("sends the approval of the answer on screen, with its file names", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    const asked: ExportFileRequest[] = [];
    await mount(store, client, async (r) => {
      asked.push(r);
      return { canceled: true };
    });
    await act(async () => calls[0]!.resolve(kitDry({ approval: APPROVAL })));
    await act(async () => button().click());
    await settle();
    expect(asked).toHaveLength(1);
    expect(asked[0]!.approved).toEqual(APPROVAL);
    expect(asked[0]!.fileNames).toEqual(APPROVAL.files);
  });

  it("a refused write says the design changed and nothing was written, asks the dry run again, and never writes by itself", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    const asked: ExportFileRequest[] = [];
    const answers: ExportFileResult[] = [{ canceled: true, conflict: "the model changed after this export was approved; nothing written" }];
    const exportParts = vi.fn<ExportParts>(async (r) => {
      asked.push(r);
      return answers.shift() ?? { canceled: true };
    });
    await mount(store, client, exportParts);
    await act(async () => calls[0]!.resolve(kitDry({ approval: APPROVAL })));
    expect(q("fabricate.conflict")).toBeNull();
    await act(async () => button().click());
    await settle();
    expect(exportParts).toHaveBeenCalledOnce();
    // In words, over the summary; no result, no cancelled state.
    const banner = q("fabricate.conflict");
    expect(banner?.textContent).toContain("The design changed after you pressed Export, so nothing was written.");
    expect(q("fabricate.result")).toBeNull();
    expect(q("fabricate-page")?.dataset.state).toBe("computing");
    // The same request on the same model is asked again, and the button waits for that answer.
    expect(calls).toHaveLength(2);
    expect(calls[1]!.params).toMatchObject({ components: ["body"], dry_run: true });
    expect(calls[1]!.params).not.toHaveProperty("approved");
    expect(button().disabled).toBe(true);
    const fresh = { model_hash: "f".repeat(64), files: ["body.stl", "fins.stl", "ring_fwd.stl"], options_digest: "d".repeat(64) };
    await act(async () => calls[1]!.resolve(kitDry({ approval: fresh, bytes: 7 })));
    expect(button().disabled).toBe(false);
    // What it found shows, with the message still there until the person acts.
    expect(q("fabricate.conflict")).not.toBeNull();
    expect(exportParts).toHaveBeenCalledOnce();
    // Export again sends the new answer's approval; the message goes once a new export starts.
    await act(async () => button().click());
    await settle();
    expect(asked.map((r) => r.approved?.model_hash)).toEqual([APPROVAL.model_hash, fresh.model_hash]);
    expect(q("fabricate.conflict")).toBeNull();
  });

  it("a change of selection clears the message", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    await mount(store, client, async () => ({ canceled: true, conflict: "changed" }));
    await act(async () => calls[0]!.resolve(kitDry({ approval: APPROVAL })));
    await act(async () => button().click());
    await settle();
    expect(q("fabricate.conflict")).not.toBeNull();
    await act(async () => store.getState().fabricate.setComponents(["fins"]));
    expect(q("fabricate.conflict")).toBeNull();
  });
});

describe("the button and the dry run it writes (finding A2)", () => {
  it("with the page replaced by History Compare, the panel keeps asking, and the button waits for the answer to what it shows", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["fins"]);
    store.getState().fabricate.setPanel({ instances: "all" });
    const asked: ExportFileRequest[] = [];
    const exportParts = vi.fn<ExportParts>(async (r) => {
      asked.push(r);
      return { canceled: true };
    });
    const showPage = await mountReplaceable(store, client, exportParts);
    const fin = (n: number) => ({ path: `fins-${n}.stl`, bytes: 1484, sha256: "0".repeat(64), component_ids: ["fins"], solids: [`fins-${n}`] });
    await act(async () => calls[0]!.resolve(kitDry({ path: "fins-1.stl", files: [fin(1), fin(2), fin(3)], skipped_reasons: [] })));
    expect(button().disabled).toBe(false);
    await showPage(false);
    expect(q("fabricate-page")).toBeNull();
    await act(async () => store.getState().fabricate.setPanel({ instances: "one" }));
    // The panel asks for itself, and its button is off until the answer to One is in.
    expect(calls).toHaveLength(2);
    expect(calls[1]!.params).toMatchObject({ components: ["fins"], instances: "one", dry_run: true });
    expect(button().disabled).toBe(true);
    await act(async () => button().click());
    expect(asked).toEqual([]);
    await act(async () => calls[1]!.resolve(kitDry({ path: "fins.stl", files: [{ ...fin(1), path: "fins.stl", solids: ["fins"] }], skipped_reasons: [] })));
    expect(button().disabled).toBe(false);
    await act(async () => button().click());
    await settle();
    expect(asked.map((r) => [r.instances, r.fileNames])).toEqual([["one", ["fins.stl"]]]);
    // Back on the page: one runner, nothing asked twice.
    await showPage(true);
    expect(calls).toHaveLength(2);
  });

  it("a model change turns the button off until the new model's answer is in", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    const exportParts = vi.fn<ExportParts>(async () => ({ canceled: true }));
    await mount(store, client, exportParts);
    await act(async () => calls[0]!.resolve(kitDry()));
    expect(button().disabled).toBe(false);
    // The hash changes while the first answer is still the store's.
    await act(async () => store.setState((s) => ({ ...s, project: { ...s.project, snapshot: { evaluated: { model_hash: "h2", components: KIT_COMPONENTS } } as never } })));
    expect(calls).toHaveLength(2);
    await act(async () => store.getState().fabricate.setDry({ ...store.getState().fabricate.dry, status: "ready" }));
    expect(button().disabled).toBe(true);
    await act(async () => button().click());
    expect(exportParts).not.toHaveBeenCalled();
  });
});

describe("the panel's controls", () => {
  it("a chip's remove drops the component, and the tree selection picks the chips while on Fabricate", async () => {
    const store = storeWithKit();
    const { client } = fakeClient();
    store.getState().fabricate.setComponents(["body", "fins"]);
    await mount(store, client);
    expect(qa("fabricate.chip").map((c) => c.dataset.id)).toEqual(["body", "fins"]);
    await act(async () => document.querySelector<HTMLButtonElement>('[aria-label="Remove Fins"]')!.click());
    expect(store.getState().fabricate.components).toEqual(["body"]);
    await act(async () => store.getState().selection.select(["rw:c/ring_fwd", "rw:c/ring_aft"], "tree"));
    expect(store.getState().fabricate.components).toEqual(["ring_fwd", "ring_aft"]);
  });

  it("tab slot controls follow the parent a tab would cut, not whether the fins are chosen (finding A11)", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body", "fins"]);
    await mount(store, client);
    await act(async () => calls[0]!.resolve(kitDry()));
    await act(async () => (q("fabricate.tab-slots") as HTMLInputElement).click());
    expect(store.getState().fabricate.panel.tabSlots).toBe(false);
    await act(async () => calls[1]!.resolve(kitDry()));
    // The body alone: its fins still cut it, so the setting stays in sight with the value it sends.
    await act(async () => store.getState().fabricate.setComponents(["body"]));
    expect((q("fabricate.tab-slots") as HTMLInputElement | null)?.checked).toBe(false);
    expect(calls).toHaveLength(3);
    expect(calls[2]!.params).toMatchObject({ components: ["body"], tab_slots: false });
    await act(async () => calls[2]!.resolve(kitDry({ files: [kitDry().files![0]!], solids: [kitDry().solids![0]!], skipped_reasons: [] })));
    expect((q("fabricate.tab-slots") as HTMLInputElement | null)?.checked).toBe(false);
    await act(async () => (q("fabricate.tab-slots") as HTMLInputElement).click());
    expect(q("fabricate.slot-clearance")).not.toBeNull();
  });

  it("a slot setting whose control is hidden is dropped, not sent (finding A11)", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    store.getState().fabricate.setPanel({ tabSlots: false, slotClearance: "0.3" });
    await mount(store, client);
    expect(calls[0]!.params).toMatchObject({ tab_slots: false, slot_clearance: "0.3 mm" });
    await act(async () => calls[0]!.resolve(kitDry()));
    // A ring has no tab entering it: no control, and no hidden value in the request.
    await act(async () => store.getState().fabricate.setComponents(["ring_fwd"]));
    expect(q("fabricate.tab-slots")).toBeNull();
    expect(store.getState().fabricate.panel).toMatchObject({ tabSlots: null, slotClearance: null });
    expect(calls).toHaveLength(2);
    expect(calls[1]!.params).not.toHaveProperty("tab_slots");
    expect(calls[1]!.params).not.toHaveProperty("slot_clearance");
  });

  it("Merge locks fin instances to All with the reason, and says no slots are needed", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body", "fins"]);
    await mount(store, client);
    await act(async () => calls[0]!.resolve(kitDry()));
    await act(async () => (q("fabricate.merge") as HTMLInputElement).click());
    expect(q("fabricate.instances")?.dataset.value).toBe("all");
    expect(q("fabricate.instances")?.textContent).toContain("Required for merge");
    expect(q("fabricate.tab-slots")).toBeNull();
    expect(document.body.textContent).toContain("No slots needed for merged fins.");
  });
});

/** Types `value` into an input as a person does, then presses Enter. */
async function typeIn(el: HTMLElement, value: string): Promise<void> {
  const input = el as HTMLInputElement;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await act(async () => void input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })));
}

describe("what the page says", () => {
  it("an emptied bed field restores the default bed, so the request carries none", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    await mount(store, client);
    await act(async () => calls[0]!.resolve(kitDry()));
    await act(async () => q("fabricate.advanced")!.click());
    await typeIn(q("fabricate.bed.x")!, "300");
    expect(store.getState().fabricate.panel.bed).toEqual(["300", "256", "256"]);
    expect(calls[1]!.params).toMatchObject({ bed: ["300 mm", "256 mm", "256 mm"] });
    await act(async () => calls[1]!.resolve(kitDry({ options: { ...kitDry().options!, bed_mm: [300, 256, 256] } })));
    // Each field, X or another, brings back the default, never the custom value the last answer used.
    for (const axis of ["x", "y"]) {
      await typeIn(q(`fabricate.bed.${axis}`)!, "300");
      expect(store.getState().fabricate.panel.bed).not.toBeNull();
      await typeIn(q(`fabricate.bed.${axis}`)!, "");
      expect(store.getState().fabricate.panel.bed, axis).toBeNull();
    }
    const last = calls.at(-1)!;
    expect(last.params).not.toHaveProperty("bed");
  });

  it("the Files view says whether the parts fit the bed, and loose pieces are not a bare fit", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    store.getState().fabricate.setPanel({ includeChildren: true });
    await mount(store, client);
    await act(async () => calls[0]!.resolve(kitDry()));
    expect(q("fabricate.bed-fit")?.textContent).toBe("Every part fits the 256 × 256 × 256 mm bed");
    expect(tones(q("fabricate.bed-fit")!)).toEqual([["good", "Every part fits the 256 × 256 × 256 mm bed"]]);
    expect(q("fabricate.bed-fit")?.dataset.fits).toBe("true");
    // Rows and the bed say sizes to one precision.
    expect(qa("fabricate.files.row").map((r) => r.querySelectorAll("td")[2]?.textContent)).toEqual(["98.0 × 98.0 × 240.0", "100.0 × 84.0 × 3.0", "94.0 × 94.0 × 6.0"]);

    await act(async () => {
      store.getState().fabricate.setComponents(["ring_fwd", "ring_aft"]);
      store.getState().fabricate.setPanel({ merge: true, includeChildren: false });
    });
    await act(async () => calls.at(-1)!.resolve(ringsMerged()));
    expect(q("fabricate.bed-fit")?.textContent).toBe("Size fits the 256 × 256 × 256 mm bed · 2 separate pieces");
    expect(q("fabricate.bed-fit")?.dataset.fits).toBe("partial");
    // The size fits in the good tone; only the loose pieces are the warning.
    expect(tones(q("fabricate.bed-fit")!)).toEqual([
      ["good", "Size fits the 256 × 256 × 256 mm bed"],
      ["warning", "2 separate pieces"],
    ]);

    // Larger than the bed: said here too, and the warning below says which.
    await act(async () => store.getState().fabricate.setPanel({ merge: false }));
    await act(async () => calls.at(-1)!.resolve(kitDry({ diagnostics: [{ code: "RW-W301", severity: "warning", path: "/c/body", message: "`body` is 98 x 98 x 240 mm, larger than the 200 x 200 x 200 mm bed along z" }], options: { ...kitDry().options!, bed_mm: [200, 200, 200] } })));
    expect(q("fabricate.bed-fit")?.textContent).toBe("1 of 3 parts is larger than the 200 × 200 × 200 mm bed");
    expect(q("fabricate.bed-fit")?.dataset.fits).toBe("false");

    // A plate whose row of parts is longer than the bed: never a green "Every part fits" beside the engine's warning.
    await act(async () => store.getState().fabricate.setPanel({ format: "3mf" }));
    const row = { code: "RW-W306", severity: "warning", path: "/c/body", message: "the 3 solids of body.3mf lie in one row 312 mm long along X, longer than the 256 x 256 x 256 mm bed" } as const;
    await act(async () => calls.at(-1)!.resolve(kitDry({ diagnostics: [row] })));
    expect(q("fabricate.bed-fit")?.textContent).toBe("Each part fits the 256 × 256 × 256 mm bed, but side by side they make a row 312 mm long");
    expect(q("fabricate.bed-fit")?.dataset.fits).toBe("false");
    expect(q("fabricate.bed-fit")?.dataset.tone).toBe("warning");
    expect(tones(q("fabricate.bed-fit")!).map(([t]) => t)).toEqual(["warning"]);

    // Design position: the engine does not check the bed, and the line says nothing.
    await act(async () => store.getState().fabricate.setPanel({ placement: "design" }));
    await act(async () => calls.at(-1)!.resolve(kitDry({ options: { ...kitDry().options!, placement: "design" } })));
    expect(q("fabricate.bed-fit")).toBeNull();
  });

  it("over a preview the heading names the part, and the Files view keeps Export preview", async () => {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["ring_fwd"]);
    await mount(store, client);
    await act(async () => calls[0]!.resolve(kitDry()));
    expect(q("page.title")?.textContent).toBe("Export preview");
    await act(async () => store.getState().fabricate.setView("preview"));
    expect(q("page.title")?.textContent).toBe("Forward ring");
    expect(q("fabricate.subtitle")?.textContent).toBe("Print orientation · 3 STL files");
    await act(async () => store.getState().fabricate.setPanel({ format: "dxf" }));
    expect(q("page.title")?.textContent).toBe("Forward ring");
    await act(async () => store.getState().fabricate.setComponents(["ring_fwd", "ring_aft"]));
    await act(async () => store.getState().fabricate.setPanel({ format: "stl", merge: true }));
    expect(q("page.title")?.textContent).toBe("Forward ring + Aft ring, merged");
  });

  async function showResult(folder: string): Promise<HTMLElement> {
    const store = storeWithKit();
    const { client, calls } = fakeClient();
    store.getState().fabricate.setComponents(["body"]);
    const exportParts = vi.fn<ExportParts>(async (): Promise<ExportFileResult> => ({ canceled: false, out: kitDry({ dry_run: false }), written: [`${folder}/body.stl`] }));
    await mount(store, client, exportParts);
    await act(async () => calls[0]!.resolve(kitDry({ approval: { model_hash: "a".repeat(64), files: ["body.stl", "fins.stl", "ring_fwd.stl"], options_digest: "d".repeat(64) } })));
    await act(async () => button().click());
    await settle();
    return q("fabricate.result.folder")!;
  }

  /** A line `line` px wide, and text 7 px a character: what fits is measured, as in a window. */
  function layout(line: number): () => void {
    Object.defineProperty(HTMLElement.prototype, "clientWidth", { configurable: true, get(this: HTMLElement) { return this.classList.contains("rw-fab__folder") ? line : 0; } });
    const rect = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      return { width: (this.textContent ?? "").length * 7, height: 16, x: 0, y: 0, top: 0, left: 0, right: 0, bottom: 0, toJSON: () => ({}) } as DOMRect;
    });
    return () => {
      // The stub shadows jsdom's own, which lives further up the chain.
      delete (HTMLElement.prototype as { clientWidth?: number }).clientWidth;
      rect.mockRestore();
    };
  }

  const folder = "/Users/someone/Documents/rockets/kit/exports/stl";

  it("the folder line shows the whole path while it fits, the whole path its tooltip and accessible name", async () => {
    const restore = layout(1000);
    try {
      const el = await showResult(folder);
      expect(el.title).toBe(folder);
      expect(el.querySelector('span[aria-hidden="true"]')?.textContent).toBe("Users / someone / Documents / rockets / kit / exports / stl");
      expect(el.querySelector(".rw-visually-hidden")?.textContent).toBe(folder);
    } finally {
      restore();
    }
  });

  it("a folder line too long for its width is shortened from the front only, keeping as many names as fit", async () => {
    // 200 px holds 28 characters: "… / rockets / kit / exports / stl" (33) does not, "… / kit / exports / stl" (23) does.
    const restore = layout(200);
    try {
      const el = await showResult(folder);
      const shown = el.querySelector('span[aria-hidden="true"]')?.textContent ?? "";
      expect(shown).toBe("… / kit / exports / stl");
      expect(shown.endsWith("stl")).toBe(true);
      // What a screen reader reads, and the tooltip: the whole path, not the shortened label.
      expect(el.title).toBe(folder);
      expect(el.querySelector(".rw-visually-hidden")?.textContent).toBe(folder);
    } finally {
      restore();
    }
  });

  it("a short folder path is never shortened", async () => {
    const restore = layout(200);
    try {
      const el = await showResult("/x/kit-stl");
      expect(el.querySelector('span[aria-hidden="true"]')?.textContent).toBe("x / kit-stl");
    } finally {
      restore();
    }
  });
});
