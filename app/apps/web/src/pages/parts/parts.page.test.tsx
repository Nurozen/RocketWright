// @vitest-environment jsdom
/**
 * The Parts page over a fake session and a renderer that only remembers what
 * it was given: the tabs and their menu, the dialogs, what each state of a
 * part says, the feature list, the parameters, and folding.
 */
import type { schema } from "@rw/contracts";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AppStore } from "../../state/store.ts";
import { allByTestId as qa, byTestId as q, renderInto, unmountAll } from "../../testing/render.tsx";
import type { KernelMeshDeps } from "../../viewport/kernel-source.ts";
import type { PreviewLook } from "../fabricate/previewView.ts";
import { entry, fakeSession, partsStore, plate, refused, took } from "./fixtures.ts";
import { PartsWorkspace } from "./PartsPage.tsx";
import { PartsRail } from "./PartsRail.tsx";
import { createPartsUi, type PartsUi } from "./partsUi.ts";
import { kernelNames } from "./PartUpgradeNote.tsx";
import { canvas, resetCanvas, scene } from "./previewDouble.ts";

vi.mock("../fabricate/previewView.ts", () => import("./previewDouble.ts"));

const wedge = new Uint8Array(readFileSync(join(import.meta.dirname, "../../../../../../crates/rw-part/tests/mesh/wedge.rwmesh")));
const KEY = "7ba4b0bb2c82263510178dd53d19c06ac186a4489323fdc5363d95e993e37a7a";
const meshDeps: KernelMeshDeps = { fetchMesh: async () => wedge, hash: async () => KEY };
const MESHES = [{ body: "f4", key: KEY, bytes: wedge.length }];

let narrow = false;
beforeEach(() => {
  narrow = false;
  resetCanvas();
  globalThis.ResizeObserver ??= class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as never;
  window.matchMedia = ((query: string) => ({ matches: narrow, media: query, addEventListener: () => undefined, removeEventListener: () => undefined })) as never;
});
afterEach(unmountAll);

interface World {
  parts: schema.PartEntry[];
  bodies?: schema.PartBodyFile[];
  /** What the STEP file dialog answers, and the session to the file. */
  file?: string | null;
  bring?: (p: Record<string, unknown>) => unknown;
  doc: (id: string) => schema.PartGetOut;
  edit: (p: Record<string, unknown>) => unknown;
  meshes?: KernelMeshDeps;
}

const docOf = (w: World, id: string, over: Partial<schema.PartGetOut> = {}) => plate({ part: id, name: w.parts.find((p) => p.id === id)?.name ?? id, meshes: MESHES, ...over });

async function open(over: Partial<World> = {}): Promise<{ world: World; store: AppStore; ui: PartsUi; edits: () => Record<string, unknown>[] }> {
  const world: World = { parts: [entry("plate"), entry("sled")], doc: (id) => docOf(world, id), edit: () => took(), ...over };
  const { client, edits } = fakeSession({ "part.list": () => ({ parts: [...world.parts], bodies: world.bodies }), "part.importBody": (p) => world.bring!(p), "part.measure": ({ part }) => ({ part, revision: "r1", numbers: { bodies: 1, volume_mm3: 10, area_mm2: 10, center_mm: [0, 0, 0] } }), "part.help": () => ({ summary: "", kinds: [], ops: [] }), "part.get": ({ part }) => world.doc(part as string), "part.edit": (p) => world.edit(p) });
  const store = await partsStore(client);
  const ui = createPartsUi();
  await renderInto(
    <>
      <PartsRail store={store} ui={ui} />
      <PartsWorkspace store={store} ui={ui} httpBase="http://127.0.0.1:9" meshDeps={world.meshes ?? meshDeps} pickStep={async () => world.file ?? null} />
    </>,
  );
  await settle();
  return { world, store, ui, edits };
}

const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 80))));
const click = (el: Element | null | undefined) => act(async () => (el as HTMLElement).click());
const type = (el: HTMLInputElement | HTMLSelectElement, value: string) =>
  act(async () => {
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), "value")!.set!.call(el, value);
    el.dispatchEvent(new Event(el instanceof HTMLSelectElement ? "change" : "input", { bubbles: true }));
  });
const key = (el: Element, k: string) => act(async () => void el.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true })));
const menuItem = (label: string) => [...document.querySelectorAll<HTMLElement>('[role^="menuitem"]')].find((i) => i.textContent?.startsWith(label));
const view = () => q("parts.view")!;

describe("the document list", () => {
  it("shows a tab for each part and opens the one that is pressed", async () => {
    await open();
    expect(qa("parts.tab").map((t) => [t.textContent, t.getAttribute("aria-selected")])).toEqual([
      ["Plate", "true"],
      ["Sled", "false"],
    ]);
    expect(view().dataset).toMatchObject({ part: "plate", state: "ready" });
    await click(qa("parts.tab")[1]);
    await settle();
    expect(q("parts")!.dataset["open"]).toBe("sled");
    expect(view().dataset).toMatchObject({ part: "sled", state: "ready" });
    expect(q("parts.view.name")!.textContent).toBe("Sled· 1 body");
  });

  it("makes a new part from the empty page", async () => {
    const { world, edits } = await open({ parts: [] });
    expect(q("parts.empty")!.textContent).toContain("No custom parts yet");
    expect(q("parts.view")).toBeNull();
    world.edit = (p) => {
      world.parts = [entry(p["part"] as string, { name: "Lid" })];
      return took();
    };
    await click(q("parts.new-first"));
    const field = document.querySelector<HTMLInputElement>('[data-testid="part-name"] input')!;
    expect(field.value).toBe("Part 1");
    await type(field, " ");
    await click(q("part-name.submit"));
    expect(edits()).toEqual([]);
    await type(field, "Lid");
    await click(q("part-name.submit"));
    await settle();
    expect(edits()).toMatchObject([{ part: "lid", ops: [{ op: "create_part", name: "Lid" }] }]);
    expect(q("part-name")).toBeNull();
    expect(q("parts")!.dataset["open"]).toBe("lid");
  });

  it("renames, duplicates and deletes from the open part's menu", async () => {
    const { world, edits } = await open();
    await click(q("parts.menu"));
    await click(menuItem("Rename"));
    await type(document.querySelector<HTMLInputElement>('[data-testid="part-name"] input')!, "Lid");
    world.edit = () => {
      world.parts = [entry("plate", { name: "Lid" }), entry("sled")];
      return took();
    };
    await click(q("part-name.submit"));
    await settle();
    expect(qa("parts.tab")[0]!.textContent).toBe("Lid");

    const ids = { Outline: "f1", "f1/p2": "p2", "f1/c3": "c3", Slab: "f4", "Rounded edge": "f5" };
    world.edit = (p) => {
      if (p["dry_run"] === true) return { applied: false, ids };
      world.parts = [...world.parts, entry("lid_copy", { name: "Lid copy" })];
      return took({ ids });
    };
    await click(q("parts.menu"));
    await click(menuItem("Duplicate"));
    await settle();
    expect(q("parts")!.dataset["open"]).toBe("lid_copy");

    world.edit = (p) => {
      world.parts = world.parts.filter((x) => x.id !== p["part"]);
      return took();
    };
    await click(q("parts.menu"));
    await click(menuItem("Delete"));
    expect(q("part-delete")!.textContent).toContain("Delete Lid copy?");
    expect(q("part-delete")!.textContent).toContain("3 features go");
    await click(q("part-delete.confirm"));
    await settle();
    expect(edits().at(-1)).toMatchObject({ part: "lid_copy", ops: [{ op: "delete_part" }] });
    expect(qa("parts.tab")).toHaveLength(2);
    expect(q("parts")!.dataset["open"]).toBe("sled");
  });

  it("does not offer to delete a part that is in use, and says where", async () => {
    await open({ parts: [entry("plate", { placed_by: ["bay"], used_by: ["sled"] }), entry("sled")] });
    await click(q("parts.menu"));
    await click(menuItem("Delete"));
    expect(q("part-delete.held")!.textContent).toBe("It is placed in the rocket as Payload bay. It is used by Sled. Take it out there first.");
    expect((q("part-delete.confirm") as HTMLButtonElement).disabled).toBe(true);
  });

  it("opens Fabricate on the part its menu exports", async () => {
    const { store } = await open();
    await click(qa("parts.tab")[1]);
    await settle();
    await click(q("parts.menu"));
    await click(menuItem("Export…"));
    expect(store.getState().ui.page).toBe("fabricate");
    expect(store.getState().fabricate).toMatchObject({ part: "sled", components: [], previous: expect.any(String) });
  });

  it("says a refusal where it was asked for: in the dialog, else over the view", async () => {
    const { world } = await open();
    world.edit = () => refused(["there is a part `part_1` already"]);
    await click(q("parts.new"));
    await click(q("part-name.submit"));
    await settle();
    expect(q("part-dialog.error")!.textContent).toContain("already");
    expect(q("parts.problem")).toBeNull();
    await key(q("part-name")!, "Escape");
    await click(q("parts.menu"));
    await click(menuItem("Duplicate"));
    await settle();
    expect(q("parts.problem")!.textContent).toContain("Plate was not duplicated.");
    await click(q("parts.problem")!.querySelector('[aria-label="Dismiss"]'));
    expect(q("parts.problem")).toBeNull();
  });
});

describe("the view", () => {
  it("says what stands in the way of the shape", async () => {
    const say = async (part: Partial<schema.PartEntry>, doc: Partial<schema.PartGetOut> = {}): Promise<[string | undefined, string]> => {
      await open({ parts: [entry("plate", part)], doc: () => plate({ meshes: MESHES, ...doc }) });
      const out: [string | undefined, string] = [view().dataset["state"], view().textContent ?? ""];
      await unmountAll();
      return out;
    };
    const cases: [Partial<schema.PartEntry>, Partial<schema.PartGetOut>, string, string][] = [
      [{ state: "building" }, {}, "building", "Building the part…"],
      [{ state: "failed", state_message: "The worker stopped twice." }, {}, "error", "could not be built. The worker stopped twice."],
      [{}, { numbers: { bodies: 0 } as never, meshes: [] }, "empty", "This part has no shape yet"],
      [{}, { meshes: [] }, "error", "built on another computer"],
      [{}, { warnings: ["this part was not built: a stand-in made its numbers up"] }, "ready", "This part was not built: a stand-in made its numbers up"],
    ];
    for (const [part, doc, state, text] of cases) {
      const [was, said] = await say(part, doc);
      expect(was, text).toBe(state);
      expect(said).toContain(text);
    }
    canvas.backend = "none";
    const [was, said] = await say({});
    expect(was).toBe("disabled");
    expect(said).toContain("needs WebGPU or WebGL");
  });

  it("offers to build a part that was built on another computer", async () => {
    const { world } = await open({ parts: [entry("plate")], doc: () => plate({ meshes: [] }) });
    expect(view().dataset["state"]).toBe("error");
    world.doc = () => plate({ meshes: MESHES });
    await click(q("parts.view.build"));
    await settle();
    expect(view().dataset["state"]).toBe("ready");
    expect(q("parts.view.build")).toBeNull();
  });

  it("shows a shape that could not be had once it is there again, though it has the same key", async () => {
    let gone = true;
    const meshes: KernelMeshDeps = { ...meshDeps, fetchMesh: async () => (gone ? null : wedge) };
    const { store } = await open({ meshes });
    expect(view().dataset["state"]).toBe("error");
    await act(async () => store.getState().parts.refresh());
    await settle();
    expect(view().dataset["state"]).toBe("error");
    gone = false;
    await act(async () => store.getState().parts.refresh());
    await settle();
    expect(view().dataset["state"]).toBe("ready");
    expect(q("parts.view.error")).toBeNull();
    await unmountAll();
    // Nobody has to wait for news: it can be built from there.
    gone = true;
    await open({ meshes });
    gone = false;
    await click(q("parts.view.build"));
    await settle();
    expect(view().dataset["state"]).toBe("ready");
  });

  it("goes to each standard view from the cube or its menu, and cuts on a plane that moves", async () => {
    await open();
    const pose = () => (canvas.look as PreviewLook).pose!.dir.map((x) => Math.round(x * 100) / 100);
    expect(q("parts.view-cube")!.dataset["view"]).toBe("iso");
    await click(q("parts.view-cube.top"));
    await settle();
    expect(q("parts.view-cube")!.dataset["view"]).toBe("top");
    expect(pose()).toEqual([0, 1, 0]);
    await click(q("parts.views"));
    await click(menuItem("Left"));
    await settle();
    expect(q("parts.view-cube")!.dataset["view"]).toBe("left");
    expect(pose()).toEqual([-1, 0, 0]);

    expect((canvas.look as PreviewLook).section).toBe(false);
    expect(q("section-bar")).toBeNull();
    await click(q("parts.section"));
    expect((canvas.look as PreviewLook).section).toBe(true);
    const { min, max } = scene().box;
    expect(Number(view().dataset["sectionAt"])).toBeCloseTo((min.y + max.y) / 2, 2);
    const slider = q("section-bar.position") as HTMLInputElement;
    await type(slider, String(min.y + 1));
    const at = Number(view().dataset["sectionAt"]);
    expect(at).toBeCloseTo(min.y + 1, 0);
    // The part's y is the world's -z: what is past the plane stays.
    expect(scene().section.normal.toArray().map((x) => Math.round(x) + 0)).toEqual([0, 0, -1]);
    expect(scene().section.constant).toBeCloseTo(-at, 2);
    await click(q("section-bar.axis-x"));
    expect(view().dataset["section"]).toBe("x");
    expect(Number(view().dataset["sectionAt"])).toBeCloseTo((min.x + max.x) / 2, 2);
    const before = scene().section.normal.x;
    await click(q("section-bar.flip"));
    expect(scene().section.normal.x).toBe(-before);
    await click(q("parts.section"));
    expect(q("section-bar")).toBeNull();
  });

  it("keeps the person's view when the open part changes, and frames another part afresh", async () => {
    const { world, store } = await open();
    expect(canvas.kept).toEqual([false]);
    world.doc = (id) => docOf(world, id, { revision: "r2", meshes: [...MESHES, { body: "f9", key: KEY, bytes: 1 }] });
    await act(() => store.getState().parts.refresh());
    await settle();
    expect(canvas.kept).toEqual([false, true]);
    await click(qa("parts.tab")[1]);
    await settle();
    expect(canvas.kept.at(-1)).toBe(false);
  });
});

describe("the feature list", () => {
  it("lists the features in order, says which failed and why, and filters", async () => {
    const [outline, slab, round] = plate().features;
    await open({ parts: [entry("plate")], doc: () => plate({ meshes: MESHES, features: [outline!, { ...slab!, status: "suppressed" }, { ...round!, status: "failed", message: "the edge is gone" }] }) });
    expect(qa("parts.feature").map((f) => [f.dataset["feature"], f.dataset["status"]])).toEqual([
      ["f1", "ok"],
      ["f4", "suppressed"],
      ["f5", "failed"],
    ]);
    expect(qa("parts.feature")[1]!.title).toBe("Slab · Extrude · switched off");
    expect(qa("parts.feature")[2]!.textContent).toContain("The edge is gone.");
    await click(q("parts.features.filter"));
    await type(q("parts.features.query") as HTMLInputElement, "extrude");
    expect(qa("parts.feature").map((f) => f.dataset["feature"])).toEqual(["f4"]);
    await type(q("parts.features.query") as HTMLInputElement, "zzz");
    expect(qa("parts.feature")).toEqual([]);
    expect(q("parts.features")!.textContent).toContain("No");
    await click(q("parts.features.filter"));
    expect(qa("parts.feature")).toHaveLength(3);
  });

  it("chooses a feature with the mouse and the arrow keys", async () => {
    const { store } = await open();
    await click(qa("parts.feature")[0]);
    expect(store.getState().parts.feature).toBe("f1");
    await key(qa("parts.feature")[0]!, "ArrowDown");
    expect(document.activeElement).toBe(qa("parts.feature")[1]);
    await key(document.activeElement!, "End");
    expect(store.getState().parts.feature).toBe("f5");
    expect(qa("parts.feature").map((f) => f.tabIndex)).toEqual([-1, -1, 0]);
    await key(document.activeElement!, "Escape");
    expect(store.getState().parts.feature).toBeNull();
  });
});

describe("the parameters", () => {
  const input = (name: string) => document.querySelector<HTMLInputElement>(`[data-param="${name}"] input`)!;
  const enter = async (el: HTMLInputElement, value: string) => {
    await act(async () => el.focus());
    await type(el, value);
    await key(el, "Enter");
    await settle();
  };

  it("writes a changed value once, and shows an expression as it is written", async () => {
    const { edits, store, world } = await open();
    expect(input("half").value).toBe("= params.width / 2");
    expect(input("half").title).toBe("Comes to 20 mm.");
    await enter(input("width"), "40 mm");
    expect(edits()).toEqual([]);
    world.doc = (id) => docOf(world, id, { params: [{ ...plate().params[0]!, value: "54 mm" as never }] });
    await enter(input("width"), " 54 mm ");
    expect(edits()).toMatchObject([{ ops: [{ op: "set_param", name: "width", value: "54 mm" }] }]);
    expect([input("width").value, input("width").nextElementSibling!.textContent]).toEqual(["54", "mm"]);
    // A bare number is in the unit beside it.
    await enter(input("width"), "54");
    expect(edits()).toHaveLength(1);
    await enter(input("width"), "6");
    expect(edits().at(-1)).toMatchObject({ ops: [{ op: "set_param", name: "width", value: "6 mm" }] });
    expect(store.getState().parts.problem).toBeNull();
  });

  it("keeps a refused value beside the reason until Escape", async () => {
    const { world, edits } = await open();
    world.edit = () => refused(["`= 1 +` ends too soon"]);
    await enter(input("width"), "= 1 +");
    expect(input("width").value).toBe("= 1 +");
    expect(q("parts.param.error")!.textContent).toContain("ends too soon");
    await enter(input("width"), " ");
    expect(q("parts.param.error")!.textContent).toBe("Give a value, such as 20 mm.");
    expect(edits()).toHaveLength(1);
    await act(async () => input("width").focus());
    await key(input("width"), "Escape");
    expect(input("width").value).toBe("40");
    expect(q("parts.param.error")).toBeNull();
    expect(edits()).toHaveLength(1);
  });

  it("says over the view that a value was refused once its row is gone: with another part, or behind a dialog", async () => {
    const { world, store } = await open();
    let answer: (v: unknown) => void = () => undefined;
    world.edit = () => new Promise((r) => (answer = r));
    await act(async () => input("width").focus());
    await type(input("width"), "60 mm");
    await key(input("width"), "Enter");
    await act(async () => store.getState().parts.show("sled"));
    await settle();
    await act(async () => answer(refused(["Rounded edge fails"])));
    await settle();
    expect(q("parts.problem")!.textContent).toContain("Plate: width was not set to 60 mm");
    expect(q("parts.problem")!.textContent).toContain("Rounded edge fails");
  });

  it("adds one by its name, its value and what it measures, and says why it will not", async () => {
    const { world, edits } = await open();
    const form = () => q("parts.params.new");
    const said = () => q("parts.params.new.error")?.textContent;
    const [name, value] = ["Name of the new parameter", "Value of the new parameter"].map((l) => () => document.querySelector<HTMLInputElement>(`input[aria-label="${l}"]`)!) as [() => HTMLInputElement, () => HTMLInputElement];
    const kind = () => form()!.querySelector("select")!;
    await click(q("parts.params.add"));
    expect(document.activeElement).toBe(name());
    await click(q("parts.params.new.add"));
    expect(said()).toBe("Give it a name, such as wall_height.");
    await type(name(), "Width");
    await click(q("parts.params.new.add"));
    expect(said()).toBe("There is a parameter width already.");
    await type(name(), "Wall height");
    await type(value(), "tall");
    await click(q("parts.params.new.add"));
    expect(said()).toContain("Give a value, such as 20 mm");
    expect(edits()).toEqual([]);
    // A bare number is in the project's unit, and a name after = is the part's own.
    await type(value(), "20");
    world.edit = () => refused(["wall_height is taken"]);
    await click(q("parts.params.new.add"));
    await settle();
    expect(said()).toContain("wall_height is taken");
    expect([name().value, value().value]).toEqual(["Wall height", "20"]);
    world.edit = () => took();
    await type(value(), "= width / 2");
    await click(q("parts.params.new.add"));
    await settle();
    expect(edits()).toMatchObject([
      { label: "Add parameter wall_height", ops: [{ op: "set_param", add: true, name: "wall_height", value: "20 mm", kind: "length" }] },
      { ops: [{ op: "set_param", add: true, name: "wall_height", value: "= params.width / 2", kind: "length" }] },
    ]);
    expect([form(), document.activeElement]).toEqual([null, q("parts.params.add")]);
    await click(q("parts.params.add"));
    await type(name(), "holes");
    await type(value(), "4");
    await type(kind(), "count");
    await click(q("parts.params.new.add"));
    await settle();
    expect(edits().at(-1)).toMatchObject({ ops: [{ name: "holes", value: 4, kind: "count" }] });
    await click(q("parts.params.add"));
    await key(name(), "Escape");
    expect(form()).toBeNull();
  });

  it("deletes one, and says beside it what still uses it", async () => {
    const { world, edits } = await open();
    const drop = (name: string) => click(document.querySelector<HTMLElement>(`[data-param="${name}"] [data-testid="parts.param.delete"]`)!);
    world.edit = () => refused(["half uses params.width"]);
    await drop("width");
    await settle();
    expect(edits()).toMatchObject([{ label: "Delete parameter width", ops: [{ op: "delete_param", name: "width" }] }]);
    expect(document.querySelector('[data-param="width"] [data-testid="parts.param.error"]')!.textContent).toContain("half uses params.width");
  });

  it("takes the part's own names after an = without their prefix", async () => {
    const { edits } = await open();
    await enter(input("half"), "= width / 4");
    expect(edits()).toMatchObject([{ ops: [{ op: "set_param", name: "half", value: "= params.width / 4" }] }]);
  });

  it("says so when a part has none", async () => {
    await open({ parts: [entry("plate")], doc: () => plate({ params: [], features: [], meshes: MESHES }) });
    expect(q("parts.params")!.textContent).toContain("No parameters.");
    expect(q("parts.features")!.textContent).toContain("No features yet.");
  });
});

describe("a part another version of the CAD kernel worked out", () => {
  const upgrade = (result: schema.PartUpgradeResult, changes: string[] = []): schema.PartUpgrade => ({ built_with: "v0.76.0@1111aaaa", now: "v0.77.0@2222bbbb", result, changes });

  it("says what is another in this version, and takes the new numbers when asked", async () => {
    const u = upgrade("differs", ["volume 48750 mm^3, was 48731.1 mm^3 (+0.039%)", "mate frame `f4` at [1, 2, 3] mm, was [1, 2, 2] mm", "12 names of faces, edges and corners, were 11", "names that are new: `f4:side:c3`"]);
    const { world, edits } = await open({ parts: [entry("plate", { revision: "r1", state: "differs", state_message: "in the session's words", upgrade: u })], doc: () => plate({ state: "differs", meshes: MESHES, upgrade: u, rebuilt: { bodies: 1 } as never }) });
    expect(q("parts.upgrade")!.textContent).toContain("This version builds the part differentlyCAD kernel 0.76.0 worked out its numbers; this version has 0.77.0. They stay as they are until you take the new ones.");
    expect([...q("parts.upgrade.changes")!.children].map((c) => c.textContent)).toEqual(["Volume 48750 mm³, was 48731.1 mm³ (+0.039%)", "Mate frame Slab at (1, 2, 3) mm, was (1, 2, 2) mm", "12 names of faces, edges and corners, were 11"]);
    expect(q("parts.view.note")).toBeNull();
    world.parts = [entry("plate", { revision: "r1" })];
    world.doc = () => plate({ meshes: MESHES });
    await click(q("parts.upgrade.accept"));
    await settle();
    expect(edits().map((e) => e["ops"])).toEqual([[{ op: "accept_rebuilt" }]]);
    expect(q("parts.upgrade")).toBeNull();
  });

  it("tells the two apart by as little as they differ in", () => {
    const names = (built_with: string, now: string) => Object.values(kernelNames({ built_with, now }));
    expect(names("v0.78.0@1111aaaa2222", "v0.79.0@5aa5a232+579d1e6c2bee.2")).toEqual(["0.78.0", "0.79.0"]);
    expect(names("v0.79.0@1111aaaa2222+579d1e6c2bee.2", "v0.79.0@5aa5a232+579d1e6c2bee.2")).toEqual(["0.79.0 (1111aaaa)", "0.79.0 (5aa5a232)"]);
    expect(names("v0.79.0@5aa5a232+579d1e6c2bee.1", "v0.79.0@5aa5a232+579d1e6c2bee.2")).toEqual(["0.79.0 (worker 579d1e6c.1)", "0.79.0 (worker 579d1e6c.2)"]);
  });

  it("offers nothing to take of a part it cannot build, and tells of agreement beside the numbers", async () => {
    const u = upgrade("cannot_build", ["`Rounded edge` fails: the radius is too large"]);
    await open({ parts: [entry("plate", { state: "differs", upgrade: u })], doc: () => plate({ state: "differs", meshes: MESHES, upgrade: u }) });
    expect(q("parts.upgrade")!.textContent).toContain("This version cannot build the part");
    expect(q("parts.upgrade")!.textContent).toContain("Rounded edge fails: the radius is too large");
    expect(q("parts.upgrade.accept")).toBeNull();
    await unmountAll();
    const { ui } = await open({ parts: [entry("plate", { upgrade: upgrade("agrees") })] });
    expect(q("parts.upgrade")).toBeNull();
    await act(async () => ui.setMeasure(true));
    expect(q("parts.measure.upgrade")!.textContent).toBe("Worked out by CAD kernel 0.76.0. This version's, 0.77.0, makes the same of it.");
  });
});

describe("STEP bodies of other programs", () => {
  const came = (id: string, over: Partial<schema.PartImportBodyOut> = {}) => ({ id, path: `lib/bodies/${id}.step`, replaced: false, body_count: 2, bodies: [], min_mm: [0, 0, 0], max_mm: [30, 20, 10.5], notes: ["the file's colours are left out"], model_hash: "h", step: "step:9", ...over });

  it("lists them with where each is used, and brings one in under a name no part has", async () => {
    const asked: Record<string, unknown>[] = [];
    const { world } = await open({ bodies: [{ id: "battery_pack", path: "lib/bodies/battery_pack.step", bytes: 106086, used_by: ["sled"] }], file: "/in/Sled.STEP" });
    world.bring = (p) => {
      asked.push(p);
      world.bodies = [...world.bodies!, { id: p["id"] as string, path: "x", bytes: 300 }];
      return came(p["id"] as string);
    };
    await click(q("parts.bodies"));
    expect(qa("part-bodies.row").map((r) => r.textContent)).toEqual(["Battery packUsed by Sled106 kB"]);
    await click(q("part-bodies.import"));
    await settle();
    expect(asked).toEqual([{ projectId: "p", path: "/in/Sled.STEP", id: "sled_2" }]);
    expect(q("part-bodies.said")!.textContent).toBe("Sled 2 is in the project: 2 solids, 30 × 20 × 10.5 mm.The file's colours are left out");
    expect(qa("part-bodies.row").map((r) => r.textContent)).toEqual(["Battery packUsed by Sled106 kB", "Sled 2Not used yet1 kB"]);
  });

  it("asks before one takes the place of another, and says why a file is refused", async () => {
    const asked: Record<string, unknown>[] = [];
    const { world } = await open({ bodies: [{ id: "motor", path: "x", bytes: 2e6, used_by: ["sled"] }], file: "/in/motor.stp" });
    world.bring = (p) => {
      asked.push(p);
      if (asked.length > 2) throw new Error("`motor` cannot be used as a body: it has an open solid");
      return came(p["id"] as string);
    };
    await click(q("parts.bodies"));
    await click(q("part-bodies.import"));
    expect(asked).toEqual([]);
    expect(q("part-bodies.clash")!.textContent).toContain("The project has a Motor already. Put in its place, this one changes Sled.");
    await click(q("part-bodies.both"));
    await settle();
    await click(q("part-bodies.import"));
    await click(q("part-bodies.replace"));
    await settle();
    expect(asked.map(({ id, replace }) => [id, replace])).toEqual([["motor_2", undefined], ["motor", true]]);
    await click(q("part-bodies.import"));
    await click(q("part-bodies.replace"));
    await settle();
    expect(q("part-bodies.said")!.dataset["tone"]).toBe("danger");
    expect(q("part-bodies.said")!.textContent).toContain("it has an open solid");
    // Nothing chosen, nothing asked.
    world.file = null;
    await click(q("part-bodies.import"));
    expect(asked).toHaveLength(3);
  });
});

describe("a thread in the feature list", () => {
  it("has its size beside its name, and a cosmetic one what is left to do", async () => {
    const thread = (id: string, internal: boolean, modelled: boolean) => ({ id, name: id, kind: "thread", status: "ok" as const, fields: {}, thread: { size: "M5", diameter_mm: 5, pitch_mm: 0.8, length_mm: 20, internal, modelled } });
    await open({ doc: () => plate({ features: [thread("Cap", false, true), thread("Hole", true, false), thread("Rod", false, false)], meshes: MESHES }) });
    expect(qa("parts.feature.thread").map((t) => [t.textContent, t.dataset["toDo"]])).toEqual([["M5", undefined], ["M5 · to tap", "true"], ["M5 · to cut", "true"]]);
    expect(qa("parts.feature").map((f) => f.getAttribute("aria-label"))).toEqual(["Cap · Thread · M5 thread, pitch 0.8 mm, 20 mm long", "Hole · Thread · M5 thread, pitch 0.8 mm, 20 mm long, not in the shape: still to be tapped", "Rod · Thread · M5 thread, pitch 0.8 mm, 20 mm long, not in the shape: still to be cut"]);
  });
});

describe("in a narrow window", () => {
  it("starts with the panels folded to icons, and unfolds them on request", async () => {
    narrow = true;
    await open();
    expect(q("parts.rail")!.dataset["folded"]).toBe("true");
    expect(q("parts.params")).toBeNull();
    expect(qa("parts.feature")[0]!.textContent).toBe("");
    expect(qa("parts.feature")[0]!.getAttribute("aria-label")).toBe("Outline · Sketch");
    await click(q("parts.fold"));
    expect(q("parts.rail")!.dataset["folded"]).toBe("false");
    expect(q("parts.params")).not.toBeNull();
    await click(q("parts.fold"));
    expect(q("parts.rail")!.dataset["folded"]).toBe("true");
  });
});
