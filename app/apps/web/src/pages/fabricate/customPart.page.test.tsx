// @vitest-environment jsdom
/**
 * Custom parts in Fabricate and Quick export (R6.11) over a fake session: a
 * custom part is exported by itself, whether or not a component places it,
 * with the formats the engine says it can be written as.
 */
import { decodePreviewSolid, type ExportFileRequest, type ExportPreview, type schema } from "@rw/contracts";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { componentRef } from "../../state/index.ts";
import type { RpcLike } from "../../state/rpc.ts";
import type { AppStore } from "../../state/store.ts";
import { allByTestId as qa, byTestId as q, renderInto, unmountAll } from "../../testing/render.tsx";
import type { KernelMeshDeps } from "../../viewport/kernel-source.ts";
import { clearQuickAnswer, clearQuickPictures, QuickExport, QuickExportContext } from "../assembly/QuickExport.tsx";
import { exportPart } from "../parts/exportPart.ts";
import { entry } from "../parts/fixtures.ts";
import { choiceOf } from "./customPart.ts";
import { ExportPartsBody, ExportPartsFooter, type ExportParts } from "./ExportPartsPanel.tsx";
import { FabricatePage } from "./FabricatePage.tsx";
import { fakeExportClient, kitDry, KIT_COMPONENTS, OPTIONS, sha, storeWith } from "./fixtures.ts";
import { withPartPreviews } from "./partPreviews.ts";
import { clearRowThumbs } from "./rowThumbs.ts";

const place = (id: string, document: string, params: object = {}) => ({ id, name: id === "tray" ? "Tray" : "Light carrier", containment: "inner", cut: false, instances: [{}, {}], shape: { type: "part", document, params } });
const COMPONENTS = [...KIT_COMPONENTS, place("tray", "sled"), place("lights", "carrier", { gap: { value: 0.002, dim: "length" } })] as unknown as schema.EvalComponent[];
const PARTS = [entry("sled", { name: "Electronics sled", placed_by: ["tray"] }), entry("carrier", { name: "Carrier", placed_by: ["lights"] }), entry("spare", { name: "Spare bracket" })];

/** What the engine answers for one custom part: no component, where it was drawn, and why a flat file cannot be. */
function partDry(id: string, format = "stl", bodies = 1): schema.ExportOut {
  const step = format === "step";
  const names = step || bodies === 1 ? [id] : Array.from({ length: bodies }, (_, i) => `${id}-part${i + 1}`);
  const flat = "a custom part has no flat outline to cut along yet";
  return {
    path: `${names[0]}.${format}`,
    bytes: 359484,
    sha256: sha("a"),
    dry_run: true,
    files: names.map((n) => ({ path: `${n}.${format}`, bytes: 359484, sha256: sha("a"), solids: [n] })),
    solids: names.map((name) => ({ name, component_ids: [], size_mm: [150, 58, 33], min_mm: [0, -29, -13], max_mm: [150, 29, 20], volume_mm3: 48731.11908, parts: step ? bodies : 1, cuts: 0, tab_slots: 0, ...(step ? { faces: 49 } : { triangles: 7188 }) })),
    options: { ...OPTIONS, placement: "design", tolerance_mm: step ? 0 : 0.02, tab_slots: false, include_children: false },
    formats: [{ format: "stl", writable: true }, { format: "3mf", writable: true }, { format: "step", writable: true }, { format: "dxf", writable: false, reason: flat }, { format: "svg", writable: false, reason: flat }],
    writable_formats: ["stl", "3mf", "step"],
    approval: { model_hash: sha("e"), files: names.map((n) => `${n}.${format}`), options_digest: sha("d") },
  } as schema.ExportOut;
}

const fake = () => fakeExportClient({ preview: () => ({ solids: [], svg: null, coarsened: false }), other: {} });

function storeOf(): AppStore {
  const store = storeWith(COMPONENTS);
  store.setState((s) => ({ ...s, parts: { ...s.parts, list: PARTS, open: "spare" } }));
  return store;
}

async function mount(store: AppStore, client: RpcLike, exportParts: ExportParts = async () => null) {
  await renderInto(
    <>
      <FabricatePage store={store} client={client} />
      <ExportPartsBody store={store} client={client} />
      <ExportPartsFooter store={store} exportParts={exportParts} />
    </>,
  );
}

const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));
const click = (el: Element | null | undefined) => act(async () => (el as HTMLElement).click());
const state = (f: string) => q(`fabricate.format.${f}`)!.dataset["state"];
const text = (id: string) => q(id)?.textContent ?? null;

afterEach(async () => {
  await unmountAll();
  clearRowThumbs();
  clearQuickAnswer();
  clearQuickPictures();
});

describe("what is picked in the tree", () => {
  it("stands for components, or for one custom part, never for both", () => {
    expect(choiceOf(["body", "fins"], COMPONENTS)).toEqual({ components: ["body", "fins"], part: null, leftOut: [] });
    expect(choiceOf(["tray"], COMPONENTS)).toEqual({ components: [], part: "sled", leftOut: [] });
    expect(choiceOf(["tray", "body"], COMPONENTS)).toEqual({ components: ["body"], part: null, leftOut: ["tray"] });
    expect(choiceOf(["tray", "lights"], COMPONENTS)).toEqual({ components: [], part: "sled", leftOut: ["lights"] });
    expect(choiceOf([], COMPONENTS)).toEqual({ components: [], part: null, leftOut: [] });
  });
});

describe("a custom part in Fabricate", () => {
  it("offers STL, 3MF and STEP, says why DXF and SVG are not there, and asks for the part by itself", async () => {
    const store = storeOf();
    const { client, calls } = fake();
    store.getState().fabricate.setPart("spare");
    await mount(store, client);
    expect(calls.map((c) => c.params)).toEqual([{ projectId: "p", format: "stl", part: "spare", dry_run: true }]);
    await act(async () => calls[0]!.resolve(partDry("spare")));
    expect(["stl", "3mf", "step", "dxf", "svg"].map(state)).toEqual(["enabled", "enabled", "enabled", "disabled", "disabled"]);
    expect(text("fabricate.format.dxf.reason fabricate.format.svg.reason")).toBe("A custom part has no flat outline to cut along yet.");
    expect(text("fabricate.subtitle")).toBe("Spare bracket · 1 STL file");
    expect(qa("fabricate.files.row").map((r) => [r.dataset["part"], r.dataset["component"], r.dataset["file"], r.dataset["status"]])).toEqual([["spare", "", "spare.stl", "ready"]]);
    expect(text("fabricate.files.row")).toContain("Spare bracket");
    expect(text("fabricate.summary.file")).toContain("1 body");
    // Only what a custom part has: no children, merge, instances, slots, bed or wall.
    for (const id of ["include-children", "merge", "instances", "tab-slots", "advanced"]) expect(q(`fabricate.${id}`), id).toBeNull();
    expect(text("fabricate.placement")).toBe("PlacementAs drawn");
    expect((q("fabricate.tolerance") as HTMLInputElement).value).toBe("0.02");
    expect((q("fabricate.export") as HTMLButtonElement).disabled).toBe(false);
  });

  it("writes STEP without a tolerance and says the surfaces are exact", async () => {
    const store = storeOf();
    const { client, calls } = fake();
    store.getState().fabricate.setPart("spare");
    store.getState().fabricate.setPanel({ tolerance: "0.1", bed: ["200", "200", "200"], includeChildren: true, merge: true });
    const asked: ExportFileRequest[] = [];
    await mount(store, client, async (r) => {
      asked.push(r);
      return { canceled: false, out: { ...partDry("spare", "step", 2), dry_run: false }, written: ["/x/spare.step"] };
    });
    expect(calls[0]!.params).toEqual({ projectId: "p", format: "stl", part: "spare", tolerance: "0.1 mm", dry_run: true });
    await act(async () => calls[0]!.resolve(partDry("spare", "stl", 2)));
    // One file for each body, none of them amiss.
    expect(qa("fabricate.files.row").map((r) => r.dataset["status"])).toEqual(["ready", "ready"]);
    expect(qa("fabricate.files.row").map((r) => r.querySelector(".rw-fab-files__name")!.textContent)).toEqual(["Spare bracket, body 1", "Spare bracket, body 2"]);
    await click(q("fabricate.format.step"));
    expect(calls[1]!.params).toEqual({ projectId: "p", format: "step", part: "spare", dry_run: true });
    await act(async () => calls[1]!.resolve(partDry("spare", "step", 2)));
    expect(q("fabricate.tolerance")).toBeNull();
    expect(qa("fabricate.files.row").map((r) => r.dataset["status"])).toEqual(["ready"]);
    expect(text("fabricate.summary.file")).toContain("2 bodies · 49 faces");
    await click(q("fabricate.export"));
    await settle();
    expect(asked).toEqual([{ projectId: "p", format: "step", part: "spare", fileNames: ["spare.step"], defaultName: "spare.step", approved: partDry("spare", "step").approval }]);
    expect(text("fabricate.result.settings")).toBe("Export settingsSpare bracketAs drawn · Exact surfaces");
  });

  it("lists every custom part once, unused ones too, and takes one or components, not both", async () => {
    const store = storeOf();
    const { client } = fake();
    store.getState().fabricate.setComponents(["body"]);
    await mount(store, client);
    await click(q("fabricate.components.add"));
    expect([...document.querySelectorAll('[role^="menuitem"]')].map((i) => i.textContent)).toEqual([...KIT_COMPONENTS.map((c) => c.name), "Electronics sled", "Carrier", "Spare bracket"]);
    await click(document.querySelector(`[data-item="part:spare"]`));
    expect(store.getState().fabricate).toMatchObject({ components: [], part: "spare" });
    expect(text("fabricate.chip.part")).toContain("Spare bracket");
    act(() => store.getState().fabricate.setComponents(["body"]));
    expect(store.getState().fabricate).toMatchObject({ components: ["body"], part: null });
  });

  it("says what is left out of a mixed pick, and that a placement's own values are not in the file", async () => {
    const store = storeOf();
    const { client } = fake();
    await mount(store, client);
    act(() => store.getState().selection.select([componentRef("body"), componentRef("tray")], "tree"));
    expect(store.getState().fabricate).toMatchObject({ components: ["body"], part: null, leftOut: ["tray"] });
    expect(text("fabricate.left-out")).toBe("Tray is left out: a custom part is exported by itself.");
    act(() => store.getState().selection.select([componentRef("lights")], "tree"));
    expect(store.getState().fabricate).toMatchObject({ components: [], part: "carrier", leftOut: [] });
    expect(q("fabricate.left-out")).toBeNull();
    expect(text("fabricate.own-values")).toBe("Light carrier gives the part values of its own. The file has the part's own values.");
  });

  it("asks again when the history moves on, though the rocket is the same", async () => {
    const store = storeOf();
    const { client, calls } = fake();
    store.getState().fabricate.setPart("spare");
    await mount(store, client);
    await act(async () => calls[0]!.resolve(partDry("spare")));
    await act(async () => store.setState((s) => ({ ...s, project: { ...s.project, snapshot: { ...s.project.snapshot, history: { steps: [{ seq: 4 }], revisions: [] } } as never } })));
    expect(calls).toHaveLength(2);
  });

  it("does not keep a format the other kind of export has", () => {
    const f = () => storeRef.getState().fabricate;
    const storeRef = storeOf();
    f().setComponents(["ring_fwd"]);
    f().setPanel({ format: "dxf" });
    f().setPart("spare");
    expect(f().panel.format).toBe("stl");
    f().setPanel({ format: "step" });
    f().setPart("sled");
    expect(f().panel.format).toBe("step");
    f().setComponents(["body"]);
    expect(f().panel.format).toBe("stl");
  });

  it("leaves the command out of the reason a custom part was skipped", async () => {
    const store = storeOf();
    const { client, calls } = fake();
    store.getState().fabricate.setComponents(["body"]);
    await mount(store, client);
    await act(async () => calls[0]!.resolve(kitDry({ skipped: ["tray"], skipped_reasons: [{ id: "tray", reason: "A custom part is exported by itself (`rw export step <path> --part sled`)." }] })));
    expect(text("fabricate.skipped-note")).toBe("Skipped Tray · A custom part is exported by itself.");
  });
});

describe("ways in", () => {
  it("from the Parts page it is the part on screen, or the one its menu was opened on", async () => {
    const store = storeOf();
    store.setState((s) => ({ ...s, ui: { ...s.ui, page: "parts" } }));
    store.getState().selection.select([componentRef("body")], "tree");
    await act(async () => store.getState().ui.goToPage("fabricate"));
    expect(store.getState().fabricate).toMatchObject({ part: "spare", components: [], previous: "parts" });
    store.setState((s) => ({ ...s, ui: { ...s.ui, page: "parts" } }));
    await act(async () => exportPart(store, "carrier"));
    expect(store.getState().fabricate.part).toBe("carrier");
  });

  it("Quick export of a component that places a part exports the part, once", async () => {
    const store = storeOf();
    const { client, calls } = fake();
    await renderInto(
      <QuickExportContext.Provider value={{ client, writeParts: async () => null }}>
        <QuickExport store={store} id="lights" />
      </QuickExportContext.Provider>,
    );
    expect(calls[0]!.params).toEqual({ projectId: "p", format: "stl", part: "carrier", dry_run: true });
    await act(async () => calls[0]!.resolve(partDry("carrier")));
    expect(q("quick-export.instances")).toBeNull();
    expect(q("quick-export")!.textContent).toContain("As drawn · Tolerance 0.02 mm");
    expect(q("quick-export.own-values")).not.toBeNull();
    expect(q("quick-export.format.step")!.dataset["state"]).toBe("enabled");
  });
});

describe("the preview of a custom part", () => {
  const wedge = new Uint8Array(readFileSync(join(import.meta.dirname, "../../../../../../crates/rw-part/tests/mesh/wedge.rwmesh")));
  const KEY = "7ba4b0bb2c82263510178dd53d19c06ac186a4489323fdc5363d95e993e37a7a";
  const deps: KernelMeshDeps = { fetchMesh: async () => wedge, hash: async () => KEY };

  const ask = async (bodies: number, format: "stl" | "step"): Promise<ExportPreview> => {
    const asked: string[] = [];
    const client = { call: async (method: string) => (asked.push(method), { meshes: Array.from({ length: bodies }, (_, i) => ({ body: `f${i}`, key: KEY, bytes: 1 })) }) } as unknown as RpcLike;
    const out = await withPartPreviews(client, "http://h", deps).call("export.preview", { projectId: "p", format, part: "sled" });
    expect(asked).toEqual(["part.get"]);
    return out;
  };

  it("is the worker's meshes under the names of the export's solids", async () => {
    expect((await ask(1, "stl")).solids.map((s) => s.name)).toEqual(["sled"]);
    const apart = (await ask(2, "stl")).solids;
    expect(apart.map((s) => s.name)).toEqual(["sled-part1", "sled-part2"]);
    const [one] = (await ask(2, "step")).solids;
    const half = decodePreviewSolid(apart[0]!);
    const whole = decodePreviewSolid(one!);
    expect(one!.name).toBe("sled");
    expect([whole.positions.length, whole.indices.length]).toEqual([2 * half.positions.length, 2 * half.indices.length]);
    expect(whole.indices[half.indices.length]).toBe(half.indices[0]! + half.positions.length / 3);
  });

  it("says when there is nothing to draw, and lets every other question through", async () => {
    await expect(ask(0, "stl")).rejects.toThrow("not at hand");
    const { client, previews } = fake();
    await withPartPreviews(client, "http://h", deps).call("export.preview", { projectId: "p", format: "stl", components: ["body"] });
    expect(previews).toEqual([{ projectId: "p", format: "stl", components: ["body"] }]);
  });
});
