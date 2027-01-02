// @vitest-environment jsdom
/**
 * Custom parts in Fabricate and Quick export (R6.11) over a fake session: a
 * custom part is exported by itself, whether or not a component places it,
 * with the formats the engine says it can be written as.
 */
import type { ExportFileRequest, schema } from "@rw/contracts";
import { act } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { componentRef } from "../../state/index.ts";
import { RpcCallError, type RpcLike } from "../../state/rpc.ts";
import type { AppStore } from "../../state/store.ts";
import { allByTestId as qa, byTestId as q, renderInto, unmountAll } from "../../testing/render.tsx";
import { clearQuickAnswer, clearQuickPictures, QuickExport, QuickExportContext } from "../assembly/QuickExport.tsx";
import { exportPart } from "../parts/exportPart.ts";
import { entry } from "../parts/fixtures.ts";
import { choiceOf } from "./customPart.ts";
import { ExportPartsBody, ExportPartsFooter, type ExportParts } from "./ExportPartsPanel.tsx";
import { FabricatePage } from "./FabricatePage.tsx";
import { fakeExportClient, kitDry, KIT_COMPONENTS, OPTIONS, sha, storeWith } from "./fixtures.ts";
import { clearRowThumbs } from "./rowThumbs.ts";

const place = (id: string, document: string, params: object = {}) => ({ id, name: id === "tray" ? "Tray" : "Light carrier", containment: "inner", cut: false, instances: [{}, {}], shape: { type: "part", document, params } });
const COMPONENTS = [...KIT_COMPONENTS, place("tray", "sled"), place("lights", "carrier", { gap: { value: 0.002, dim: "length" } })] as unknown as schema.EvalComponent[];
const PARTS = [entry("sled", { name: "Electronics sled", placed_by: ["tray"] }), entry("carrier", { name: "Carrier", placed_by: ["lights"] }), entry("spare", { name: "Spare bracket" })];

const THREADS: schema.PartThread[] = [
  { feature: "Cap thread", size: "M6", diameter_mm: 6, pitch_mm: 1, length_mm: 12, internal: false, modelled: true },
  { feature: "Insert", size: "1/4-20 UNC", diameter_mm: 6.35, pitch_mm: 1.27, length_mm: 8, internal: true, modelled: false },
];

/** What the engine answers for one custom part: no component, where it was drawn, and why a flat file cannot be. */
function partDry(id: string, format = "stl", bodies = 1): schema.ExportOut {
  const step = format === "step";
  const names = step || bodies === 1 ? [id] : Array.from({ length: bodies }, (_, i) => `${id}-part${i + 1}`);
  const flat = "DXF and SVG need a flat part: Light carrier is not flat, because a round face of Bore is not square to its flat sides. Export it as STL, 3MF or STEP.";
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
    expect(choiceOf(["body", "fins"], COMPONENTS)).toEqual({ components: ["body", "fins"], part: null, at: null, leftOut: [] });
    expect(choiceOf(["tray"], COMPONENTS)).toEqual({ components: [], part: "sled", at: null, leftOut: [] });
    expect(choiceOf(["tray", "body"], COMPONENTS)).toEqual({ components: ["body"], part: null, at: null, leftOut: ["tray"] });
    expect(choiceOf(["tray", "lights"], COMPONENTS)).toEqual({ components: [], part: "sled", at: null, leftOut: ["lights"] });
    // Picked where the rocket has it, a part is exported as it is there; in two places it is two sizes.
    expect(choiceOf(["lights"], COMPONENTS)).toEqual({ components: [], part: "carrier", at: "lights", leftOut: [] });
    expect(choiceOf(["lights", "aft"], [...COMPONENTS, { ...COMPONENTS.at(-1)!, id: "aft" }])).toMatchObject({ part: "carrier", at: null, leftOut: [] });
    expect(choiceOf([], COMPONENTS)).toEqual({ components: [], part: null, at: null, leftOut: [] });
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
    expect(text("fabricate.format.dxf.reason fabricate.format.svg.reason")).toBe("DXF and SVG need a flat part: Light carrier is not flat, because a round face of Bore is not square to its flat sides. Export it as STL, 3MF or STEP.");
    expect(text("fabricate.subtitle")).toBe("Spare bracket · 1 STL file");
    expect(qa("fabricate.files.row").map((r) => [r.dataset["part"], r.dataset["component"], r.dataset["file"], r.dataset["status"]])).toEqual([["spare", "", "spare.stl", "ready"]]);
    expect(text("fabricate.files.row")).toContain("Spare bracket");
    expect(text("fabricate.summary.file")).toContain("1 body");
    // Only what a custom part has: no children, merge, instances, slots, bed or wall.
    for (const id of ["include-children", "merge", "instances", "tab-slots", "advanced", "bed.x", "summary.threads"]) expect(q(`fabricate.${id}`), id).toBeNull();
    expect((q("fabricate.placement") as HTMLSelectElement).value).toBe("design");
    expect((q("fabricate.tolerance") as HTMLInputElement).value).toBe("0.02");
    expect((q("fabricate.export") as HTMLButtonElement).disabled).toBe(false);
  });

  it("writes STEP without a tolerance and says the surfaces are exact", async () => {
    const store = storeOf();
    const { client, calls } = fake();
    store.getState().fabricate.setPart("spare");
    store.getState().fabricate.setPanel({ tolerance: "0.1", bed: ["200", "200", "200"], includeChildren: true, merge: true, placement: "print" });
    const asked: ExportFileRequest[] = [];
    await mount(store, client, async (r) => {
      asked.push(r);
      return { canceled: false, out: { ...partDry("spare", "step", 2), dry_run: false }, written: ["/x/spare.step"] };
    });
    expect(calls[0]!.params).toEqual({ projectId: "p", format: "stl", part: "spare", placement: "print", tolerance: "0.1 mm", bed: ["200 mm", "200 mm", "200 mm"], dry_run: true });
    await act(async () => calls[0]!.resolve(partDry("spare", "stl", 2)));
    // One file for each body, none of them amiss.
    expect(qa("fabricate.files.row").map((r) => r.dataset["status"])).toEqual(["ready", "ready"]);
    expect(qa("fabricate.files.row").map((r) => r.querySelector(".rw-fab-files__name")!.textContent)).toEqual(["Spare bracket, body 1", "Spare bracket, body 2"]);
    await click(q("fabricate.format.step"));
    expect(calls[1]!.params).toEqual({ projectId: "p", format: "step", part: "spare", dry_run: true });
    await act(async () => calls[1]!.resolve(partDry("spare", "step", 2)));
    expect(q("fabricate.tolerance")).toBeNull();
    // Never turned for a printer: another CAD program reads it.
    expect(text("fabricate.placement")).toBe("PlacementAs drawn");
    expect(q("fabricate.bed.x")).toBeNull();
    expect(qa("fabricate.files.row").map((r) => r.dataset["status"])).toEqual(["ready"]);
    expect(text("fabricate.summary.file")).toContain("2 bodies · 49 faces");
    await click(q("fabricate.export"));
    await settle();
    expect(asked).toEqual([{ projectId: "p", format: "step", part: "spare", fileNames: ["spare.step"], defaultName: "spare.step", approved: partDry("spare", "step").approval }]);
    expect(text("fabricate.result.settings")).toBe("Export settingsSpare bracketAs drawn · Exact surfaces");
  });

  it("lays the part on a bed of the person's size, and says by its name that it is too long for it", async () => {
    const store = storeOf();
    const { client, calls, previews } = fake();
    store.getState().fabricate.setPart("spare");
    await mount(store, client);
    await act(async () => calls[0]!.resolve(partDry("spare")));
    await settle();
    // The picture is of what will be written: the engine is asked about the part as about components.
    expect(previews).toEqual([{ projectId: "p", format: "stl", part: "spare" }]);
    await act(async () => {
      const select = q("fabricate.placement") as HTMLSelectElement;
      select.value = "print";
      select.dispatchEvent(new Event("change", { bubbles: true }));
    });
    expect(calls[1]!.params).toEqual({ projectId: "p", format: "stl", part: "spare", placement: "print", dry_run: true });
    const flat = { ...OPTIONS, placement: "print", tolerance_mm: 0.02 } as schema.ExportOptionsUsed;
    await act(async () => calls[1]!.resolve({ ...partDry("spare"), options: flat }));
    await settle();
    expect(previews.at(-1)).toEqual({ projectId: "p", format: "stl", part: "spare", placement: "print" });
    expect(text("fabricate.bed-fit")).toBe("Fits the 256 × 256 × 256 mm bed");
    expect((q("fabricate.bed.x") as HTMLInputElement).value).toBe("256");
    act(() => store.getState().fabricate.setPanel({ bed: ["120", "120", "120"] }));
    expect(calls[2]!.params).toMatchObject({ bed: ["120 mm", "120 mm", "120 mm"] });
    const message = "`spare` is 150 x 58 x 33 mm, larger than the 120 x 120 x 120 mm bed along x";
    await act(async () => calls[2]!.resolve({ ...partDry("spare"), options: { ...flat, bed_mm: [120, 120, 120] }, diagnostics: [{ code: "RW-W301", severity: "warning", message, hint: "pass bed with your printer's size" }] } as schema.ExportOut));
    expect(text("fabricate.warning.lead")).toBe("Spare bracket is larger than the print bed.");
    expect(text("fabricate.warning")).toContain("Set your printer's bed size, or split the part in the model.");
    // The bed is no part of the picture.
    expect(previews).toHaveLength(2);
  });

  it("says which threads the file has and which are still to be cut, before and after it is written", async () => {
    const store = storeOf();
    const { client, calls } = fake();
    store.getState().fabricate.setPart("spare");
    const out = { ...partDry("spare"), threads: THREADS };
    await mount(store, client, async () => ({ canceled: false, out: { ...out, dry_run: false }, written: ["/x/spare.stl"] }));
    await act(async () => calls[0]!.resolve(out));
    const lines = (id: string) => qa(`${id}.line`).map((l) => [l.textContent, l.dataset["tone"]]);
    const said = [
      ["Cap thread · M6 thread is in the filePitch 1 mm, 12 mm long", undefined],
      ["Insert · 1/4-20 UNC thread is not in the file: still to be tappedPitch 1.27 mm, 8 mm long", "warning"],
    ];
    expect(lines("fabricate.summary.threads")).toEqual(said);
    await click(q("fabricate.export"));
    await settle();
    expect(lines("fabricate.result.threads")).toEqual(said);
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

  it("says what is left out of a mixed pick, and exports a placement at its own values or the part's", async () => {
    const store = storeOf();
    const { client, calls } = fake();
    await mount(store, client);
    act(() => store.getState().selection.select([componentRef("body"), componentRef("tray")], "tree"));
    expect(store.getState().fabricate).toMatchObject({ components: ["body"], part: null, leftOut: ["tray"] });
    expect(text("fabricate.left-out")).toBe("Tray is left out: a custom part is exported by itself.");
    act(() => store.getState().selection.select([componentRef("lights")], "tree"));
    expect(store.getState().fabricate).toMatchObject({ components: [], part: "carrier", at: "lights", leftOut: [] });
    expect(q("fabricate.left-out")).toBeNull();
    expect(text("fabricate.own-values")).toBe("ValuesThe part's ownAs Light carrier has it");
    await act(async () => calls[0]!.reject(new Error("superseded")));
    expect(calls.at(-1)!.params).toEqual({ projectId: "p", format: "stl", part: "carrier", components: ["lights"], dry_run: true });
    await act(async () => calls.at(-1)!.resolve(partDry("lights")));
    expect(text("fabricate.subtitle")).toBe("Carrier as Light carrier has it · 1 STL file");
    expect(text("fabricate.files.row")).toContain("Light carrier");
    await act(async () => {
      const select = q("fabricate.values-of") as HTMLSelectElement;
      select.value = "";
      select.dispatchEvent(new Event("change", { bubbles: true }));
    });
    expect(calls.at(-1)!.params).toEqual({ projectId: "p", format: "stl", part: "carrier", dry_run: true });
    const message = "the file has the part `carrier` with the values of its document; in the rocket `lights` has carrier (gap = 0.002 m)";
    await act(async () => calls.at(-1)!.resolve({ ...partDry("carrier"), diagnostics: [{ code: "RW-W307", severity: "warning", message }] } as schema.ExportOut));
    expect(text("fabricate.warning")).toContain("The rocket has Carrier at other values than this file. Light carrier has it with gap = 0.002 m. Under Values, choose Light carrier to export it as it is there.");
  });

  it("has the part's own values again when the component whose it had is gone", async () => {
    const store = storeOf();
    const { client, calls } = fake();
    store.getState().fabricate.setComponents(["lights"]);
    await mount(store, client);
    await act(async () => store.setState((s) => ({ ...s, project: { ...s.project, snapshot: { ...s.project.snapshot, evaluated: { ...s.project.snapshot!.evaluated, components: KIT_COMPONENTS } } as never } })));
    await act(async () => calls[0]!.reject(new Error("superseded")));
    expect(store.getState().fabricate).toMatchObject({ part: "carrier", at: null });
    expect(calls.at(-1)!.params).toEqual({ projectId: "p", format: "stl", part: "carrier", dry_run: true });
  });

  it("says what a part is without that is not exported for it, and what to do", async () => {
    const store = storeOf();
    const { client, calls } = fake();
    store.getState().fabricate.setPart("spare");
    await mount(store, client);
    const diagnostics = [{ code: "RW-E160", severity: "error", message: "the part `spare` comes out without `Round`: it is too large", hint: "Mend or delete it with part_edit; `part_get` says more of each." }] as schema.Diagnostic[];
    await act(async () => calls[0]!.reject(new RpcCallError("api_error", "the part `spare` is not exported, as it comes out without `Round`", { code: "invalid_input", message: "", diagnostics })));
    const said = "The part spare is not exported: it comes out without Round: it is too large. Open the part to mend or delete what does not build, or suppress it if the part is meant to be without it.";
    expect(text("fabricate.error")).toBe(said);
    expect((q("fabricate.export") as HTMLButtonElement).disabled).toBe(true);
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

  it("is asked for anew in another project, whose rocket and number of steps are the same", async () => {
    const { client, calls, previews } = fake();
    const into = async (projectId: string, commit: string, quick: boolean) => {
      const store = storeOf();
      store.setState((s) => ({ ...s, project: { ...s.project, projectId, snapshot: { ...s.project.snapshot, history: { steps: [{ seq: 1, id: "first" }, { seq: 2, id: commit }], revisions: [] } } as never } }));
      store.getState().fabricate.setPart("carrier", "lights");
      const before = calls.length;
      if (quick) await renderInto(<QuickExportContext.Provider value={{ client, writeParts: async () => null }}><QuickExport store={store} id="lights" /></QuickExportContext.Provider>);
      else await mount(store, client);
      if (calls.length > before) await act(async () => calls.at(-1)!.resolve(partDry("lights")));
      await settle();
      await unmountAll();
    };
    for (const quick of [false, true]) {
      const [asked, seen] = [calls.length, previews.length];
      // A copy of its folder, and a project in a folder of the same name, which is given the name that the closed one had.
      for (const [n, [id, commit]] of ([["p", "one"], ["p-2", "one"], ["p", "two"]] as const).entries()) {
        await into(id, commit, quick);
        expect([calls.length - asked, previews.length - seen], `${quick ? "quick" : "page"} ${id} ${commit}`).toEqual([n + 1, n + 1]);
        expect(previews.at(-1)).toMatchObject({ projectId: id, part: "carrier" });
      }
      // Nothing is asked twice of one of them, but the page's own dry run, which its store has.
      await into("p", "two", quick);
      expect(previews.length - seen).toBe(3);
    }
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
    await act(async () => calls[0]!.resolve(kitDry({ skipped: ["tray"], skipped_reasons: [{ id: "tray", reason: "A custom part is exported by itself (`rw export stl <path> --part sled`)." }] })));
    expect(text("fabricate.skipped-note")).toBe("Skipped Tray · A custom part is exported by itself.");
  });
});

describe("a part with something open on the Parts page", () => {
  /** As an extrusion that was filled in and left, and one on another part. */
  const begun = (store: AppStore): void => {
    const left = (part: string, name: string) => ({ [part]: { dialog: { part, name }, bar: null } });
    store.setState((s) => ({ ...s, parts: { ...s.parts, drafts: { ...left("carrier", "Hole 3"), ...left("sled", "Fillet 1") } as never } }));
  };

  it("is exported as it was saved, and Fabricate and Quick export say what the file is without", async () => {
    const store = storeOf();
    const { client, calls } = fake();
    store.getState().fabricate.setPart("carrier");
    await mount(store, client);
    await act(async () => calls.at(-1)!.resolve(partDry("carrier")));
    expect(q("fabricate.unsaved")).toBeNull();
    await act(async () => begun(store));
    expect(text("fabricate.unsaved")).toBe("Hole 3 is open on the Parts page and not saved, so it is not in the file.");
    await act(async () => store.getState().fabricate.setPart("spare"));
    expect(q("fabricate.unsaved")).toBeNull();
    await unmountAll();
    await renderInto(
      <QuickExportContext.Provider value={{ client, writeParts: async () => null }}>
        <QuickExport store={store} id="lights" />
      </QuickExportContext.Provider>,
    );
    expect(text("quick-export.unsaved")).toContain("Hole 3 is open on the Parts page");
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
    // As the rocket has it here.
    expect(calls[0]!.params).toEqual({ projectId: "p", format: "stl", part: "carrier", components: ["lights"], dry_run: true });
    await act(async () => calls[0]!.resolve({ ...partDry("lights"), threads: [THREADS[1]!] }));
    expect(q("quick-export.threads")!.textContent).toContain("still to be tapped");
    expect(q("quick-export.instances")).toBeNull();
    expect(q("quick-export")!.textContent).toContain("As drawn · Tolerance 0.02 mm");
    expect(q("quick-export.own-values")).not.toBeNull();
    expect(q("quick-export.format.step")!.dataset["state"]).toBe("enabled");
  });
});
