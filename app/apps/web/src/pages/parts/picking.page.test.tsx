// @vitest-environment jsdom
/**
 * Pointing at a part, as the interaction checklist asks: K10 to K13, K18 and
 * K24, each whole. The picture is not drawn here; `parts-pick.spec.ts` looks
 * at it in a browser.
 */
import type { schema } from "@rw/contracts";
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { byTestId as q, allByTestId as qa, unmountAll } from "../../testing/render.tsx";
import type { MarkRole } from "./topoMarks.ts";
import { browserDoubles, click, clickAt, dragOver, hoverAt, key, menuItem, menuLabels, openPage, settle, slabDoc, thing, type } from "./pageHarness.tsx";
import { canvas, resetCanvas, scene } from "./previewDouble.ts";

vi.mock("../fabricate/previewView.ts", () => import("./previewDouble.ts"));
vi.mock("../../viewport/kernel-source.ts", async (original) => ({ ...(await original<object>()), loadPartMesh: (await import("./slabMeshes.ts")).meshOf }));

beforeEach(() => {
  resetCanvas();
  browserDoubles();
});
afterEach(unmountAll);

const TOP = "Slab · top face";
const FRONT = "Slab · front face";
const EDGE = "Slab · edge between the front and top faces";
const CORNER = "Slab · corner between the left, front and top faces";
const nowhere = { x: 5, y: 5 };
const tip = () => q("parts.tip")?.querySelector(".rw-part-picking__words")?.textContent ?? null;
const readout = () => Object.fromEntries(qa("parts.measure.row").map((r) => [r.dataset["reading"], r.querySelector("dd")!.textContent]));

/** What the view was last asked to colour, by role. */
function marks() {
  const now: Partial<Record<MarkRole, string[]>> = {};
  const set = scene().marks.set;
  vi.spyOn(scene().marks, "set").mockImplementation((role, what) => {
    now[role] = what.map((t) => t.name);
    set(role, what);
  });
  return now;
}

describe("selecting", () => {
  it("K10: a click selects, a second click on it deselects, and more clicks add without a modifier", async () => {
    const { store } = await openPage();
    const picked = () => store.getState().parts.picks.map((p) => `${p.kind} ${p.name}`);
    await clickAt(thing("face", TOP).at);
    expect(picked()).toEqual(["face Slab/z1"]);
    await clickAt(thing("edge", EDGE).at);
    await clickAt(thing("vertex", CORNER).at);
    expect(picked()).toEqual(["face Slab/z1", "edge Slab/ex01", "vertex Slab/v001"]);
    expect(q("parts.picking")!.dataset["picked"]).toBe("3");
    await clickAt(thing("edge", EDGE).at);
    expect(picked()).toEqual(["face Slab/z1", "vertex Slab/v001"]);
    // Turning the part is not a click on it.
    await dragOver(thing("face", FRONT).at, nowhere);
    expect(picked()).toHaveLength(2);
  });

  it("K11: empty space, Space and Clear selection each deselect everything", async () => {
    const { store } = await openPage();
    const pick = async () => {
      await clickAt(thing("face", TOP).at);
      await clickAt(thing("edge", EDGE).at);
      expect(store.getState().parts.picks).toHaveLength(2);
    };
    const none = () => expect([store.getState().parts.picks, store.getState().parts.feature]).toEqual([[], null]);
    await pick();
    await clickAt(nowhere);
    none();
    await pick();
    await key(" ");
    none();
    await pick();
    await clickAt(thing("face", FRONT).at, { button: 2 });
    await click(menuItem("Clear selection"));
    none();
    // Also from the menu over nothing, and for a feature chosen in the list.
    await click(qa("parts.feature")[1]);
    await clickAt(nowhere, { button: 2 });
    await click(menuItem("Clear selection"));
    none();
    // Space in a field is a space.
    await pick();
    const field = document.querySelector<HTMLInputElement>("[data-testid='parts.param.value']")!;
    await key(" ", {}, field);
    expect(store.getState().parts.picks).toHaveLength(2);
  });

  it("K12: a box to the right takes what is inside it whole, to the left all it touches, and the two look different", async () => {
    const { store, ui } = await openPage();
    const picked = () => store.getState().parts.picks.map((p) => p.name).toSorted();
    const a = thing("vertex", CORNER).at;
    const from = { x: a.x - 25, y: a.y - 25 };
    const to = { x: a.x + 25, y: a.y + 25 };
    let mode: string | undefined;
    const see = () => (mode = q("parts.box")?.dataset["mode"]);
    // Shift, or the box tool, draws the box; a plain drag turns the part.
    await dragOver(from, to, {}, see);
    expect(mode).toBeUndefined();
    expect(picked()).toEqual([]);
    await dragOver(from, to, { shiftKey: true }, see);
    expect(mode).toBe("inside");
    const inside = picked();
    expect(inside).toContain("Slab/v001");
    expect(inside).not.toContain("Slab/z1");
    expect(inside).not.toContain("Slab/ex01");
    await key(" ");
    await key("b");
    expect(ui.get().box).toBe(true);
    await dragOver(to, from, {}, see);
    expect(mode).toBe("touch");
    expect(picked()).toEqual(expect.arrayContaining(["Slab/v001", "Slab/z1", "Slab/y0", "Slab/x0", "Slab/ex01", "Slab/ey10", "Slab/ez00"]));
    expect(picked()).not.toContain("Slab/v101");
    // Another box adds to the picks.
    const before = picked().length;
    await dragOver(to, from);
    expect(picked()).toHaveLength(before);
    // Only what the filter leaves.
    await key(" ");
    await type(q("parts.filter") as HTMLSelectElement, "edge");
    await dragOver(to, from);
    expect(picked().every((n) => n.startsWith("Slab/e"))).toBe(true);
  });

  it("K13: hovering lights up exactly that thing and names it in words; a key steps to what is behind", async () => {
    const { store } = await openPage();
    const lit = marks();
    for (const [kind, words] of [["face", TOP], ["edge", EDGE], ["vertex", CORNER], ["face", "Rounded edge · round, radius 1 mm"]] as const) {
      const t = thing(kind, words);
      await hoverAt(t.at);
      expect(tip()).toBe(words);
      expect(lit.hover).toEqual([t.name]);
      expect(tip()).not.toContain(t.name);
      await clickAt(t.at);
      expect(store.getState().parts.picks.at(-1)).toMatchObject({ kind, name: t.name });
    }
    await hoverAt(nowhere);
    expect(q("parts.tip")).toBeNull();
    expect(lit.hover).toEqual([]);

    await key(" ");
    const top = thing("face", TOP);
    await hoverAt(top.at);
    const stack = [tip()];
    await key("o");
    stack.push(tip());
    expect(q("parts.tip.depth")!.textContent).toBe("2 of 2 here");
    expect(q("parts.spoken")!.textContent).toBe(tip());
    expect(stack).toEqual([TOP, "Slab · bottom face"]);
    // The click takes what the key stepped to.
    await clickAt(top.at);
    expect(store.getState().parts.picks.map((p) => p.name)).toEqual(["Slab/z0"]);
    await key("o");
    expect(tip()).toBe(TOP);
  });

  it("K13: the keyboard reaches the same things from the view", async () => {
    const { store } = await openPage();
    const view = q("parts.view")!.querySelector("canvas")!;
    await type(q("parts.filter") as HTMLSelectElement, "edge");
    await key("ArrowRight", {}, view);
    const first = tip();
    await key("ArrowRight", {}, view);
    expect(tip()).not.toBe(first);
    await key("ArrowLeft", {}, view);
    expect(tip()).toBe(first);
    expect(q("parts.spoken")!.textContent).toBe(first);
    await key("Enter", {}, view);
    expect(store.getState().parts.picks).toMatchObject([{ kind: "edge", name: "Slab/ex00" }]);
    await key("F10", { shiftKey: true }, view);
    expect(menuLabels()).toContain("Deselect edge");
  });

  it("K18: a picked face or body marks the feature that made it, and a chosen feature lights its faces", async () => {
    // The session says the round is the pattern's, which its label does not.
    const { store } = await openPage({
      doc: () => slabDoc({ features: [...slabDoc().features, { id: "f7", name: "Copies", kind: "linear_pattern", status: "ok", fields: {} }] }),
      names: () => ({ part: "plate", revision: "r1", total: 2, names: [{ kind: "face", name: "Slab/z1", label: "", exact: true, feature: "f4" }, { kind: "face", name: "Slab/y0", label: "", exact: true, feature: "f7" }] }),
    });
    const lit = marks();
    const marked = () => qa("parts.feature").filter((f) => f.dataset["made"] === "true").map((f) => f.dataset["feature"]);
    // The pointer alone already shows whose it is.
    const over = () => qa("parts.feature").filter((f) => f.dataset["over"] === "true").map((f) => f.dataset["feature"]);
    await hoverAt(thing("face", /^Rounded edge/).at);
    expect([over(), marked()]).toEqual([["f5"], []]);
    await hoverAt(nowhere);
    expect(over()).toEqual([]);
    await clickAt(thing("face", TOP).at);
    expect(marked()).toEqual(["f4"]);
    await clickAt(thing("face", /^Rounded edge/).at);
    expect(marked()).toEqual(["f4", "f5"]);
    await key(" ");
    expect(marked()).toEqual([]);
    await clickAt(thing("face", FRONT).at);
    expect(marked()).toEqual(["f7"]);
    await key(" ");
    await type(q("parts.filter") as HTMLSelectElement, "body");
    await clickAt(thing("body", "Slab · whole body").at);
    expect(marked()).toEqual(["f4"]);

    await click(qa("parts.feature").find((f) => f.dataset["feature"] === "f5"));
    expect(store.getState().parts.picks).toEqual([]);
    expect(lit.made).toEqual(["Slab/x1"]);
    await click(qa("parts.feature").find((f) => f.dataset["feature"] === "f7"));
    expect(lit.made).toEqual(["Slab/y0"]);
    await click(qa("parts.feature").find((f) => f.dataset["feature"] === "f1"));
    expect(lit.made).toEqual([]);
  });

  it("keeps the picks a rebuilt part still has", async () => {
    const { store, world } = await openPage();
    await clickAt(thing("face", TOP).at);
    await clickAt(thing("vertex", CORNER).at);
    world.doc = () => slabDoc({ revision: "r2", meshes: [{ body: "f4", key: "slab8", bytes: 1 }] });
    await act(() => store.getState().parts.refresh());
    await settle();
    expect(store.getState().parts.picks.map((p) => p.name)).toEqual(["Slab/z1", "Slab/v001"]);
    world.doc = () => slabDoc({ revision: "r3", meshes: [{ body: "f9", key: "slab", bytes: 1 }] });
    await act(() => store.getState().parts.refresh());
    await settle();
    expect(store.getState().parts.picks).toEqual([]);
  });
});

describe("the menu on what is pointed at", () => {
  it("lists what applies to a face, a corner and the part", async () => {
    const { ui, store } = await openPage();
    await clickAt(thing("face", TOP).at, { button: 2 });
    expect(menuLabels()).toEqual(["Select face", "Select other", "Select body", "Show Slab in the list", "Edit Slab…", "Appearance", "View normal to", "Fit view", "Measure"]);
    await click(menuItem("View normal to"));
    expect(canvas.look!.pose!.dir.map((x) => Math.round(x))).toEqual([0, 1, 0]);
    await clickAt(thing("face", TOP).at, { button: 2 });
    await click(menuItem("Measure"));
    expect(ui.get().measure).toBe(true);
    expect(store.getState().parts.picks).toMatchObject([{ name: "Slab/z1" }]);
    await clickAt(nowhere, { button: 2 });
    expect(menuLabels()).toEqual(["Clear selection", "Fit view", "Appearance", "Measure the selection", "Section"]);
  });
});

describe("keys of the view", () => {
  it("turns, slides and nears the view by the keys, and leaves the arrows alone to step", async () => {
    await openPage();
    const view = document.querySelector("[data-testid='parts.view'] canvas")!;
    await key("ArrowRight", { shiftKey: true }, view);
    await key("ArrowDown", { shiftKey: true, altKey: true }, view);
    await key("+", { shiftKey: true });
    await key("-");
    expect(canvas.steered).toEqual([{ turn: [Math.PI / 16, 0] }, { slide: [0, 40] }, { closer: 1.2 }, { closer: 1 / 1.2 }]);
    expect(q("parts.tip")).toBeNull();
    await key("ArrowRight", {}, view);
    expect(canvas.steered).toHaveLength(4);
    expect(q("parts.tip")).not.toBeNull();
    // Not from a field, which takes them as typed.
    const field = document.querySelector<HTMLInputElement>("[data-testid='parts.param.value']")!;
    await key("+", {}, field);
    expect(canvas.steered).toHaveLength(4);
  });

  it("F fits, N looks square at the picked face, M measures, and none of them fires while a field has the focus", async () => {
    const { ui } = await openPage();
    const field = document.querySelector<HTMLInputElement>("[data-testid='parts.param.value']")!;
    for (const k of ["f", "n", "m", "b"]) await key(k, {}, field);
    expect([canvas.fits, ui.get().measure, ui.get().box]).toEqual([0, false, false]);
    await key("f");
    expect(canvas.fits).toBe(1);
    await key("m");
    expect(ui.get().measure).toBe(true);
    await clickAt(thing("face", FRONT).at);
    await key("n");
    expect(canvas.look!.pose!.dir.map((x) => Math.round(x))).toEqual([0, 0, 1]);
    // With a modifier the key is somebody else's.
    await key("m", { metaKey: true });
    expect(ui.get().measure).toBe(true);
  });
});

describe("measuring", () => {
  const answers: Record<string, Record<string, unknown>> = {
    '{"edge":"Slab/ex01"}': { length_mm: 40 },
    '{"edge":"Slab/ez00"}': { length_mm: 31.4159, radius_mm: 5 },
    '{"face":"Slab/z1"}': { area_mm2: 1600 },
    '{"face":"Slab/x1"}': { area_mm2: 160, radius_mm: 1 },
    '{"body":"f4"}': { numbers: { bodies: 1, volume_mm3: 6400, area_mm2: 3840, center_mm: [20, 20, 2], min_mm: [0, 0, 0], max_mm: [40, 40, 4] } },
  };
  let spacing: Partial<schema.PartMeasureOut> = {};
  const measure = (p: Record<string, unknown>) => {
    const out: Record<string, unknown> = { part: "plate", revision: "r1", ...(answers[JSON.stringify(p["a"])] ?? answers['{"body":"f4"}']) };
    if ((p["b"] as { face?: string } | undefined)?.face === "Slab/x1") return { part: "plate", revision: "r1", a: { name: "a", label: "a" }, b: { name: "b", label: "b" }, distance_mm: 12.5, ...spacing };
    if (p["b"] !== undefined) return { part: "plate", revision: "r1", b: { name: "b", label: "b" }, area_mm2: 1600, distance_mm: 12.5, angle_deg: 90 };
    if (p["density_kg_m3"] !== undefined) out["mass_kg"] = ((p["density_kg_m3"] as number) * 6400) / 1e9;
    return out;
  };

  it("K24: lengths, radii, areas, distance and angle, volume, mass and its centre, in the project's units", async () => {
    const { store, sent } = await openPage({ measure });
    store.setState((s) => ({ ...s, project: { ...s.project, snapshot: { ...s.project.snapshot, evaluated: { components: [], materials: { petg: { density: 1270 }, line: { line_density: 1 } } } } as never } }));
    await key("m");
    await settle();
    // Nothing picked: the whole part.
    expect(readout()).toMatchObject({ volume: "6,400 mm³", center: "20, 20, 2 mm" });
    expect(readout()).not.toHaveProperty("mass");

    await clickAt(thing("edge", EDGE).at);
    await settle();
    expect(q("parts.measure.of")!.textContent).toBe(EDGE);
    expect(readout()).toEqual({ length: "40 mm" });
    await key(" ");
    await clickAt(thing("edge", "Slab · edge between the left and front faces").at);
    await settle();
    expect(readout()).toEqual({ length: "31.42 mm", diameter: "10 mm", radius: "5 mm" });
    await key(" ");
    await clickAt(thing("face", /^Rounded edge/).at);
    await settle();
    expect(readout()).toEqual({ diameter: "2 mm", radius: "1 mm", area: "160 mm²" });
    await clickAt(thing("face", TOP).at);
    await settle();
    expect(readout()).toEqual({ distance: "12.5 mm", angle: "90°" });
    await clickAt(thing("face", FRONT).at);
    await settle();
    expect(q("parts.measure")!.textContent).toContain("3 things are picked");
    await settle();

    await key(" ");
    await clickAt(thing("face", TOP).at, { button: 2 });
    await click(menuItem("Select body"));
    await settle();
    await type(q("parts.measure.material") as HTMLSelectElement, "petg");
    await settle();
    expect(readout()).toEqual({ mass: "8.13 g", center: "20, 20, 2 mm", volume: "6,400 mm³", area: "3,840 mm²" });
    expect(sent.at(-1)).toMatchObject({ method: "part.measure", params: { part: "plate", a: { body: "f4" }, density_kg_m3: 1270 } });

    await act(async () => store.getState().ui.setUnits("in"));
    expect(readout()).toEqual({ mass: "0.287 oz", center: "0.7874, 0.7874, 0.0787 in", volume: "0.391 in³", area: "5.95 in²" });
  });

  it("says how far two holes are apart from axis to axis, and where each axis is", async () => {
    const round = (x: number, along: [number, number, number]): schema.PartRound => ({ at_mm: [x, 8, 2], along, diameter_mm: 3.2 });
    spacing = { axes: { distance_mm: 30, parallel: true }, round: round(0, [0, 0, 1]), other_round: round(30, [0, 0, 1]) };
    answers['{"face":"Slab/x1"}'] = { radius_mm: 1.6, round: round(0, [0, 0, 1]) };
    await openPage({ measure });
    await key("m");
    await clickAt(thing("face", /^Rounded edge/).at);
    await settle();
    expect(readout()).toEqual({ diameter: "3.2 mm", radius: "1.6 mm", axis: "0, 8, 2 mm · along Z" });
    await key(" ");
    const both = async () => {
      await clickAt(thing("face", TOP).at);
      await clickAt(thing("face", /^Rounded edge/).at);
      await settle();
      const out = { ...readout(), label: qa("parts.measure.row")[0]!.querySelector("dt")!.textContent };
      await key(" ");
      return out;
    };
    expect(await both()).toEqual({ label: "Between axes", axes: "30 mm", distance: "12.5 mm", axis: "0, 8, 2 mm · along Z · ⌀ 3.2 mm", "other-axis": "30, 8, 2 mm · along Z · ⌀ 3.2 mm" });
    spacing = { axes: { distance_mm: 4, parallel: false }, other_round: round(30, [0.6, 0, 0.8]) };
    await settle();
    expect(await both()).toEqual({ label: "Between axes, nearest", axes: "4 mm", distance: "12.5 mm", "other-axis": "30, 8, 2 mm · along (0.6, 0, 0.8) · ⌀ 3.2 mm" });
  });

  it("weighs a placed part as what it is made of, and says why a measurement failed", async () => {
    const { entry } = await import("./fixtures.ts");
    const { store, world } = await openPage({ parts: [entry("plate", { placed_by: ["bay_sled"] })], measure });
    store.setState((s) => ({ ...s, project: { ...s.project, snapshot: { ...s.project.snapshot, evaluated: { components: [{ id: "bay_sled", material: "petg" }], materials: { petg: { density: 1270 } } } } as never } }));
    await key("m");
    await settle();
    expect(readout()["mass"]).toBe("8.13 g");
    world.measure = () => {
      throw new Error("The part has not been built.");
    };
    await clickAt(thing("face", TOP).at);
    await settle();
    expect(q("parts.measure.error")!.textContent).toBe("The part has not been built.");
    await click(q("parts.measure.close"));
    expect(q("parts.measure")).toBeNull();
  });
});
