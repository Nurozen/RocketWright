// @vitest-environment jsdom
/**
 * Working on a part's features, as the interaction checklist asks: K14 to K17
 * and K19 to K21, each whole, and the parts of K22 and K23 that are here. The
 * session is one that rebuilds the part (`fakePart.ts`), so what a dry run
 * leaves alone is seen to be left alone. `parts-features.spec.ts` does the
 * same in a browser over the real one.
 */
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { byTestId as q, allByTestId as qa, unmountAll } from "../../testing/render.tsx";
import { needsSlab, fakePart, upTo, type FakePart } from "./fakePart.ts";
import { helpOf } from "./fixtures.ts";
import { browserDoubles, click, clickAt, key, menuItem, menuLabels, openPage, settle, thing, type } from "./pageHarness.tsx";
import { canvas, resetCanvas, scene } from "./previewDouble.ts";
import { SHORTCUTS } from "./shortcuts.ts";

vi.mock("../fabricate/previewView.ts", () => import("./previewDouble.ts"));
vi.mock("../../viewport/kernel-source.ts", async (original) => ({ ...(await original<object>()), loadPartMesh: (await import("./slabMeshes.ts")).meshOf }));

const ROW_PX = 30;
beforeEach(() => {
  resetCanvas();
  browserDoubles();
  // Rows one under the other, so there is somewhere to drag them.
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    const row = this.matches('[data-testid="parts.feature"]') ? qa("parts.feature").indexOf(this as HTMLElement) : -1;
    const [top, width, height] = row === -1 ? [0, 0, 0] : [row * ROW_PX, 200, ROW_PX];
    return { x: 0, y: top, left: 0, top, width, height, right: width, bottom: top + height } as DOMRect;
  });
});
afterEach(async () => {
  await unmountAll();
  vi.restoreAllMocks();
});

async function open(part: FakePart = fakePart()) {
  const page = await openPage({ doc: () => part.doc(), edit: (p) => part.edit(p), help: helpOf });
  const settled = page.store.getState().parts.doc!.revision;
  return { ...page, part, parts: () => page.store.getState().parts, settled };
}

const row = (id: string) => qa("parts.feature").find((f) => f.dataset["feature"] === id)!;
const list = () => [...q("parts.features.list")!.children].map((r) => (r as HTMLElement).dataset["feature"] ?? (r.getAttribute("data-testid") === "parts.rollback" ? "bar" : "new"));
const rolled = () => qa("parts.feature").filter((f) => f.dataset["rolled"] === "true").map((f) => f.dataset["feature"]);
const dialog = () => q("parts.dialog");
const field = (name: string) => document.querySelector<HTMLElement>(`[data-testid="parts.dialog.field"][data-field="${name}"]`)!;
const size = (name: string) => field(name).querySelector("input")!;
const rightClick = (el: Element) => act(async () => void el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 5, clientY: 5 })));
const twice = (el: Element) => act(async () => void el.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
/** How high the part on show is (mm). */
const height = () => Math.max(...scene().solids.map((s) => s.mesh.geometry.boundingBox?.max.z ?? (s.mesh.geometry.computeBoundingBox(), s.mesh.geometry.boundingBox!.max.z)));

/** Drags a row, or the bar, to where row `to` begins; the number of rows is the end. */
async function dragRow(el: Element, to: number, let_go = true): Promise<void> {
  const send = (target: EventTarget, name: string, y: number) => act(async () => void target.dispatchEvent(new PointerEvent(name, { bubbles: true, cancelable: true, clientX: 20, clientY: y, button: 0 })));
  await send(el, "pointerdown", 1);
  await send(window, "pointermove", 10);
  await send(window, "pointermove", to * ROW_PX + 1);
  if (let_go) {
    await send(window, "pointerup", to * ROW_PX + 1);
    await settle();
  }
}

const TOP = "Slab · top face";
const EDGE = "Slab · edge between the front and top faces";
const nowhere = { x: 5, y: 5 };

describe("the context menu", () => {
  it("K14: lists what applies to a face, an edge, a feature and the part, and each action does it", async () => {
    const { parts, part, edits } = await open();
    // A face: what is made on a flat one, and its look.
    await clickAt(thing("face", TOP).at, { button: 2 });
    const face = menuLabels();
    expect(face).toEqual(["Select face", "Select other", "Select body", "Show Slab in the list", "Edit Slab…", "New sketch on this face", "Fillet its edges…", "Plane from this face…", "Appearance", "View normal to", "Fit view", "Measure"]);
    await click(menuItem("Appearance"));
    expect(menuItem("Blue")).toBeDefined();
    expect(menuItem("No color of its own")).toBeDefined();
    part.edit = () => ({ applied: true, summary: "" });
    await click(menuItem("Blue"));
    expect(edits().at(-1)).toMatchObject({ ops: [{ op: "set_appearance", on: [{ face: "Slab/z1" }], look: { color: "#3f74b8" } }] });
    await clickAt(thing("face", TOP).at, { button: 2 });
    await click(menuItem("Appearance"));
    await click(menuItem("No color of its own"));
    expect((edits().at(-1)!["ops"] as object[])[0]).toEqual({ op: "set_appearance", on: [{ face: "Slab/z1" }] });
    // An edge: rounded, but not looked at square on, nor colored.
    await clickAt(thing("edge", EDGE).at, { button: 2 });
    const edge = menuLabels();
    expect(edge).toContain("Fillet edge…");
    for (const other of ["View normal to", "Appearance", "Plane from this face…", "Select face"]) expect(edge).not.toContain(other);
    await key("Escape");
    // The part itself.
    await clickAt(nowhere, { button: 2 });
    expect(menuLabels()).toEqual(["Fit view", "Appearance", "Measure the part", "Section"]);
    await key("Escape");
    await unmountAll();

    // A feature: its own menu, whose actions open its dialog and move the bar.
    const again = await open();
    await rightClick(row("f4"));
    expect(menuLabels()).toEqual(["Edit…", "Rename", "Roll to here", "Move up", "Move down", "Suppress", "Delete"]);
    await click(menuItem("Edit…"));
    await settle();
    expect(dialog()!.dataset["feature"]).toBe("f4");
    await click(q("parts.dialog.cancel"));
    await rightClick(row("f4"));
    await click(menuItem("Roll to here"));
    expect(again.parts().bar).toBe("f4");
    // Only what applies: the first cannot go up, the last cannot go down, and one that is off can come back.
    await rightClick(row("f1"));
    expect(menuLabels()).not.toContain("Move up");
    await click(menuItem("Roll to end"));
    expect(again.parts().bar).toBeNull();
    await rightClick(row("f5"));
    expect(menuLabels()).not.toContain("Move down");
    expect(menuLabels()).not.toContain("Roll to here");
    await click(menuItem("Suppress"));
    await settle();
    expect(row("f5").dataset["status"]).toBe("suppressed");
    await rightClick(row("f5"));
    expect(menuLabels()).toContain("Unsuppress");
    await click(menuItem("Unsuppress"));
    await settle();
    expect(row("f5").dataset["status"]).toBe("ok");
    await rightClick(row("f5"));
    await click(menuItem("Delete"));
    await settle();
    expect(list()).toEqual(["f1", "f4", "bar"]);
    expect(again.part.steps).toEqual(["Suppress Rounded edge", "Unsuppress Rounded edge", "Delete Rounded edge"]);
    expect(parts().dialog).toBeNull();
  });
});

describe("a feature in the list", () => {
  it("K15: a double click opens its dialog with its values, and renaming types over the name in place", async () => {
    const { part } = await open();
    await twice(row("f5"));
    await settle();
    expect(dialog()!.dataset["feature"]).toBe("f5");
    expect(dialog()!.querySelector("h2")!.textContent).toBe("Rounded edge");
    expect(size("radius").value).toBe("1 mm");
    expect(qa("parts.dialog.ref").map((r) => r.querySelector(".rw-feature-refs__words")!.textContent)).toEqual([EDGE]);
    expect(field("tangent_chain").querySelector("input")!.checked).toBe(true);
    expect(field("overflow").querySelector("select")!.value).toBe("keep_edges");
    await key("Escape");
    expect(dialog()).toBeNull();

    await rightClick(row("f5"));
    await click(menuItem("Rename"));
    const name = () => q("parts.feature.name") as HTMLInputElement | null;
    expect(row("f5").contains(name())).toBe(true);
    expect(name()!.value).toBe("Rounded edge");
    expect(dialog()).toBeNull();
    await type(name()!, "Front round");
    await key("Enter", {}, name()!);
    await settle();
    expect(name()).toBeNull();
    expect(dialog()).toBeNull();
    expect(row("f5").querySelector(".rw-feature-row__name")!.textContent).toBe("Front round");
    // Escape leaves the name as it was.
    await key("F2", {}, row("f5"));
    await type(name()!, "Other");
    await key("Escape", {}, name()!);
    await settle();
    expect(part.steps).toEqual(["Rename Rounded edge to Front round"]);
    expect(row("f5").textContent).toContain("Front round");
  });

  it("K16: the rollback bar goes to any place by drag, arrows and menu, saves nothing, and new features go in at it", async () => {
    const { parts, part, settled } = await open(fakePart({ judge: needsSlab }));
    const bar = () => q("parts.rollback")!;
    const shown = () => q("parts.view")!.dataset["showing"];
    expect(list()).toEqual(["f1", "f4", "f5", "bar"]);
    expect(rolled()).toEqual([]);
    // To any place, the start too.
    for (const [to, order, off] of [
      [2, ["f1", "f4", "bar", "f5"], ["f5"]],
      [0, ["bar", "f1", "f4", "f5"], ["f1", "f4", "f5"]],
      [1, ["f1", "bar", "f4", "f5"], ["f4", "f5"]],
    ] as const) {
      await dragRow(bar(), to);
      expect(list()).toEqual(order);
      expect(rolled()).toEqual(off);
    }
    // The part as it stood there: before the slab there is none.
    expect(shown()).toBe("rolled");
    expect(thing.bind(null, "face", TOP)).toThrow();
    // Chosen, the arrows take it a step at a time.
    await click(bar());
    expect(bar().getAttribute("aria-selected")).toBe("true");
    await key("ArrowDown", {}, bar());
    await settle();
    expect(list()).toEqual(["f1", "f4", "bar", "f5"]);
    expect(thing("face", TOP)).toBeDefined();
    await key("ArrowUp", {}, bar());
    expect(list()).toEqual(["f1", "bar", "f4", "f5"]);
    // The menu's two.
    await rightClick(row("f4"));
    await click(menuItem("Roll to here"));
    expect(parts().bar).toBe("f4");
    await rightClick(row("f4"));
    await click(menuItem("Roll to end"));
    await settle();
    expect([list().at(-1), parts().bar, rolled()]).toEqual(["bar", null, []]);
    // Nothing of this was written.
    expect(part.steps).toEqual([]);
    expect(parts().doc!.revision).toBe(settled);
    expect(part.features.map((f) => f.status)).toEqual(["ok", "ok", "ok"]);

    // A feature made while the bar is up goes in at it, and the bar to just after it.
    await rightClick(row("f4"));
    await click(menuItem("Roll to here"));
    await settle();
    await clickAt(thing("face", TOP).at, { button: 2 });
    await click(menuItem("Plane from this face…"));
    await settle();
    // The bar stays in the list while the dialog is open, and stays put.
    expect(list()).toEqual(["f1", "f4", "new", "bar", "f5"]);
    expect(bar().getAttribute("aria-disabled")).toBe("true");
    await key("ArrowUp", {}, bar());
    expect(list()).toEqual(["f1", "f4", "new", "bar", "f5"]);
    await key("Enter");
    await settle();
    expect(dialog()).toBeNull();
    expect(list()).toEqual(["f1", "f4", "f10", "bar", "f5"]);
    expect(part.features.map((f) => f.id)).toEqual(["f1", "f4", "f10", "f5"]);
    expect(part.steps).toEqual(["Add Plane 1"]);
    // Those after it are only hidden, not switched off.
    expect(part.features.at(-1)!.status).toBe("ok");
  });

  it("K17: a dragged feature moves; a move that breaks something is made, and what broke is marked with its reason", async () => {
    const { part, edits } = await open(fakePart({ judge: needsSlab }));
    // Where it goes shows while it is held.
    await dragRow(row("f5"), 1, false);
    expect(row("f4").dataset["drop"]).toBe("before");
    await key("Escape", {}, window);
    expect(part.steps).toEqual([]);
    await dragRow(row("f5"), 1);
    expect(list()).toEqual(["f1", "f5", "f4", "bar"]);
    expect(edits().at(-1)).toMatchObject({ ops: [{ op: "move_feature", feature: "f5", after: "f1" }], label: "Move Rounded edge" });
    expect(row("f5").dataset["status"]).toBe("failed");
    expect(row("f5").textContent).toContain("1 edge it was made on is no longer there.");
    // Nothing is dropped: all three are there, and back in order it builds again.
    expect(part.features.map((f) => [f.id, f.status])).toEqual([["f1", "ok"], ["f5", "failed"], ["f4", "ok"]]);
    await dragRow(row("f5"), 3);
    expect(part.features.map((f) => [f.id, f.status])).toEqual([["f1", "ok"], ["f4", "ok"], ["f5", "ok"]]);
    // Dropped where it was, it is not moved.
    await dragRow(row("f4"), 2);
    expect(part.steps).toEqual(["Move Rounded edge", "Move Rounded edge"]);
    // The keyboard's way.
    await key("ArrowUp", { altKey: true }, row("f4"));
    await settle();
    expect(list()).toEqual(["f4", "f1", "f5", "bar"]);
    expect(document.activeElement).toBe(row("f4"));
  });
});

describe("a feature's dialog", () => {
  it("K19: tries each value in the view, commits on the tick or Enter, leaves all as it was on Escape, and takes a size by hand", async () => {
    const { part, edits, store, settled } = await open();
    const tries = () => edits().filter((e) => e["dry_run"] === true).length;
    await twice(row("f4"));
    await settle();
    expect(height()).toBe(4);
    const before = tries();
    await type(size("distance"), "9 mm");
    await settle(250);
    expect(height()).toBe(9);
    expect(tries()).toBe(before + 1);
    expect(q("parts.view")!.dataset["showing"]).toBe("preview");
    // Without the preview the part shows as it was before the feature.
    await click(q("parts.dialog.preview"));
    await settle();
    expect(q("parts.view")!.dataset["showing"]).toBe("before");
    await click(q("parts.dialog.preview"));
    await key("Escape");
    await settle();
    expect([dialog(), height(), part.steps, store.getState().parts.doc!.revision]).toEqual([null, 4, [], settled]);
    expect(part.features[1]!.fields!["distance"]).toBe("4 mm");

    // The tick.
    await twice(row("f4"));
    await settle();
    await type(size("distance"), "9 mm");
    await click(q("parts.dialog.accept"));
    await settle();
    expect([dialog(), height(), part.features[1]!.fields!["distance"]]).toEqual([null, 9, "9 mm"]);
    expect(edits().at(-1)).toMatchObject({ ops: [{ op: "change_feature", feature: "f4", set: { distance: "9 mm" } }], label: "Change Slab" });

    // By hand: the handle goes along the extrusion, and the field follows it.
    await twice(row("f4"));
    await settle();
    const handle = () => q("parts.handle")!;
    expect(handle().getAttribute("aria-label")).toBe("Distance handle");
    expect(q("parts.handle.tag")!.textContent).toBe("9 mm");
    const pull = (name: string, y: number) => act(async () => void handle().dispatchEvent(new PointerEvent(name, { bubbles: true, cancelable: true, clientX: 0, clientY: y, button: 0 })));
    await pull("pointerdown", 0);
    await pull("pointermove", -40);
    await pull("pointerup", -40);
    await settle(250);
    const pulled = Number.parseFloat(size("distance").value);
    expect(pulled).toBeGreaterThan(9);
    expect(q("parts.handle.tag")!.textContent).toBe(size("distance").value);
    expect(height()).toBeCloseTo(pulled);
    // Enter, from the field.
    await key("Enter", {}, size("distance"));
    await settle();
    expect(part.features[1]!.fields!["distance"]).toBe(`${pulled} mm`);
    expect(part.steps).toEqual(["Change Slab", "Change Slab"]);
    // Accepted unchanged, it is no step of the history.
    await twice(row("f4"));
    await settle();
    await key("Enter");
    await settle();
    expect([dialog(), part.steps.length]).toEqual([null, 2]);
  });

  it("K20: a failed feature is marked, the count at the top filters to it, and lost edges are counted, not guessed", async () => {
    const part = fakePart({ judge: needsSlab });
    part.features = part.features.map((f) => (f.id === "f5" ? { ...f, fields: { edges: [{ edge: "Slab/ex01" }, { edge: "Slab/ey10" }], radius: "1 mm" } } : f));
    await open(part);
    expect(q("parts.features.failed")).toBeNull();
    await dragRow(row("f5"), 1);
    expect(row("f5").dataset["status"]).toBe("failed");
    expect(row("f5").querySelector(".rw-feature-row__alert")).not.toBeNull();
    expect(q("parts.features.failed")!.textContent).toBe("1 failed");
    await click(q("parts.features.failed"));
    expect(qa("parts.feature").map((f) => f.dataset["feature"])).toEqual(["f5"]);
    await click(q("parts.features.failed"));
    expect(qa("parts.feature")).toHaveLength(3);
    expect(row("f5").textContent).toContain("2 edges it was made on are no longer there.");
    await twice(row("f5"));
    await settle();
    expect(q("parts.dialog.said")!.textContent).toContain("2 edges it was made on are no longer there.");
    // Both stay in the field, each marked, until the person says what takes their place.
    expect(qa("parts.dialog.ref").map((r) => r.dataset["lost"])).toEqual(["true", "true"]);
    expect(q("parts.dialog.instead")).toBeNull();
    await key("Escape");
    expect(part.features[1]!.fields!["edges"]).toHaveLength(2);
  });

  it("K21: says what is wrong in a person's terms, with the size that builds, and offers it", async () => {
    const { part, parts, edits } = await open(fakePart({ judge: upTo(0.9), features: fakePart().features.map((f) => (f.id === "f5" ? { ...f, fields: { ...f.fields, radius: "0.5 mm" } } : f)) }));
    await twice(row("f5"));
    await settle();
    await type(size("radius"), "1 mm");
    await settle(250);
    const said = () => q("parts.dialog.said")!.textContent;
    expect(said()).toContain(`Radius 1 mm is too large for the faces beside “${EDGE}”. It builds at 0.9 mm.`);
    // Where the size is typed, and nothing in it is for a program.
    expect(field("radius").contains(q("parts.dialog.said"))).toBe(true);
    expect(said()).not.toMatch(/f\d|kernel|part_|Slab\//);
    expect(dialog()!.dataset["state"]).toBe("failed");
    // The tick does not look ready, and says why.
    expect(q("parts.dialog.accept")!.title).toBe("Cannot be applied yet. It does not build as it is");
    // The view shows the size that builds, and says that it is another.
    expect(q("parts.view")!.dataset["showing"]).toBe("would");
    expect(q("parts.view.preview")!.textContent).toBe("Preview at 0.9 mm · not applied");
    // So does the tag beside what is drawn, and the handle stands there.
    expect(q("parts.handle.tag")!.textContent).toBe("R 0.9 mm");
    expect(q("parts.handle")!.getAttribute("aria-valuetext")).toBe("0.9 mm");
    const tried = edits().length;
    await type(size("radius"), "1.2 mm");
    await settle(250);
    expect([q("parts.view")!.dataset["showing"], edits().length]).toEqual(["would", tried + 1]);
    await type(size("radius"), "1 mm");
    await settle(250);
    // Accepting writes nothing until the person says to leave it broken.
    await click(q("parts.dialog.accept"));
    await settle();
    expect(part.steps).toEqual([]);
    expect(q("parts.dialog.force")).not.toBeNull();
    await click(q("parts.dialog.fix"));
    await settle(250);
    expect([size("radius").value, dialog()!.dataset["state"], q("parts.dialog.said")]).toEqual(["0.9 mm", "ready", null]);
    // What was typed that is no size says so at once.
    await type(size("radius"), "wide");
    expect(field("radius").textContent).toContain("Give a value, such as 20 mm");
    await type(size("radius"), "0.9 mm");
    await key("Enter", {}, size("radius"));
    await settle();
    expect(part.features[2]!.fields!["radius"]).toBe("0.9 mm");
    expect(parts().dialog).toBeNull();
  });

  it("offers to let a round roll past the edge beside it, where that builds as well", async () => {
    const judge: FakePart["judge"] = (f, before) => {
      const none = upTo(0.9)(f, before);
      if (none === null || f.fields?.["overflow"] === "roll_past") return null;
      return { ...none, hint: `${none.hint}, or with \`overflow\` set to \`roll_past\`` };
    };
    await open(fakePart({ judge }));
    await twice(row("f5"));
    await settle();
    await type(size("radius"), "1.2 mm");
    await settle(250);
    expect(q("parts.dialog.fix")!.textContent).toBe("Use 0.9 mm");
    await click(q("parts.dialog.fix.past"));
    await settle(250);
    expect([size("radius").value, field("overflow").querySelector("select")!.value, dialog()!.dataset["state"]]).toEqual(["1.2 mm", "roll_past", "ready"]);
  });

  it("K22, in part: a size takes an expression", async () => {
    const { part } = await open();
    await twice(row("f4"));
    await settle();
    await type(size("distance"), "= half / 2");
    await key("Enter", {}, size("distance"));
    await settle();
    expect(part.features[1]!.fields!["distance"]).toBe("= params.half / 2");
  });

  it("fills its field from the view, and says what an earlier feature's change would break", async () => {
    const { part } = await open(fakePart({ judge: (f, before) => (f.kind === "fillet" && Number.parseFloat(String(before.find((x) => x.id === "f4")?.fields?.["distance"])) > 20 ? { message: "the slab is too high for it" } : null) }));
    await twice(row("f5"));
    await settle();
    const other = "Slab · edge between the right and top faces";
    const refs = () => qa("parts.dialog.ref").length;
    await clickAt(window.__rwParts!.topo("edge").find((e) => e.name === "Slab/ey10" || e.words === other)!.at!);
    expect(refs()).toBe(2);
    await clickAt(thing("edge", EDGE).at);
    expect(refs()).toBe(1);
    await key("Escape");
    await twice(row("f4"));
    await settle();
    await type(size("distance"), "30 mm");
    await click(q("parts.dialog.accept"));
    await settle();
    expect(part.steps).toEqual([]);
    expect(q("parts.dialog.refused")!.textContent).toContain("It would leave a later feature broken.");
    expect(q("parts.dialog.refused")!.textContent).toContain("Rounded edge: The slab is too high for it.");
    await click(q("parts.dialog.force"));
    await settle();
    expect(part.features.map((f) => f.status)).toEqual(["ok", "ok", "failed"]);
  });
});

describe("the late kinds", () => {
  it("K19: a thread's size is typed as words, its style takes the clearance and the chamfer away, and a long one says that it goes on", async () => {
    const part = fakePart();
    let land: (() => void) | null = null;
    let slow = false;
    const { parts } = await (async () => {
      const page = await openPage({ doc: () => part.doc(), help: helpOf, edit: (p) => (slow && p["dry_run"] === true ? new Promise((done) => (land = () => done(part.edit(p)))) : part.edit(p)) as never });
      return { parts: () => page.store.getState().parts };
    })();
    await clickAt(thing("face", TOP).at);
    await click(q("parts.tool.hole.more"));
    await click(menuItem("Thread"));
    await settle();
    expect(parts().dialog).toMatchObject({ kind: "thread", values: { face: { face: "Slab/z1" }, size: "" } });
    expect(dialog()!.dataset["state"]).toBe("incomplete");
    const input = size("size");
    expect([document.activeElement, input.placeholder]).toEqual([input, "Such as M6"]);
    expect([field("clearance"), field("chamfer")]).not.toContain(null);
    await click(q("parts.dialog.accept"));
    expect(field("size").textContent).toContain("Still to be given, such as M6.");

    slow = true;
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval", "Date"] });
    try {
      await type(input, "M8x1");
      await settle(200);
      expect(q("parts.dialog.slow")).toBeNull();
      await act(async () => void vi.advanceTimersByTime(14_000));
      expect(q("parts.dialog.slow")!.textContent).toMatch(/^Building it: 14 s so far\. A long thread can take a minute or more\. You can go on/);
    } finally {
      vi.useRealTimers();
    }
    slow = false;
    await act(async () => land!());
    await settle(200);
    expect(q("parts.dialog.slow")).toBeNull();
    expect(dialog()!.dataset["state"]).toBe("ready");
    await type(field("style").querySelector("select")!, "cosmetic");
    expect([field("clearance"), field("chamfer")]).toEqual([null, null]);
    await settle(200);
    await key("Enter");
    await settle();
    expect(part.features.at(-1)).toMatchObject({ kind: "thread", name: "Thread 1", fields: { size: "M8x1", style: "cosmetic" } });
    expect(part.features.at(-1)!.fields).not.toHaveProperty("clearance");
    // The button now makes what was made last.
    expect(q("parts.tool.thread")).not.toBeNull();
    expect(q("parts.tool.hole")).toBeNull();
  });

  it("K19: thicken takes curves that are clicked in the drawing, or chosen by name", async () => {
    const at = (id: string, x: number, y: number) => ({ id, type: "point", at: [x, y] });
    const part = fakePart();
    part.features = [
      ...part.features,
      {
        id: "f6",
        name: "Rib",
        kind: "sketch",
        status: "ok",
        fields: { on: { plane: "xy" }, entities: [at("p1", 0, 0), at("p2", 20, 0), at("p3", 20, 10), { id: "l4", type: "line", start: "p1", end: "p2" }, { id: "l5", type: "line", start: "p2", end: "p3" }, { id: "b6", type: "spline", through: ["p1", "p3"] }] } as never,
      },
    ];
    const asked: unknown[] = [];
    const page = await openPage({
      doc: () => part.doc(),
      help: helpOf,
      edit: (p) => part.edit(p),
      // Where it lies is not in the part: that is asked for with the spline.
      sketch: (p) => (asked.push([p["feature"], p["place"]]), { part: "plate", feature: p["feature"], frame: { origin_mm: [0, 0, 0], x: [1, 0, 0], y: [0, 1, 0], normal: [0, 0, 1] }, solved: { status: "under", freedom: 1, points: {}, drawn: { b6: [{ type: "line", from: [0, 0], to: [20, 10] }] } } }),
    });
    const parts = () => page.store.getState().parts;
    await click(q("parts.tool.thicken"));
    await settle();
    expect(parts().dialog).toMatchObject({ kind: "thicken", active: "curves" });
    const pick = (ref: string) => qa("parts.sketch-pick").find((g) => g.dataset["ref"] === ref);
    // The spline is as the worker draws it; what is in no other sketch of its own is not asked about.
    expect(asked).toEqual([["f6", true]]);
    expect(qa("parts.sketch-pick").map((g) => g.dataset["ref"])).toEqual(["f1/c3", "f6/l4", "f6/l5", "f6/b6"]);
    expect(field("curves").textContent).toContain("Pick drawn curves in the view");
    const press = (el: Element | undefined) => act(async () => void el!.dispatchEvent(new MouseEvent("click", { bubbles: true })));
    await act(async () => void pick("f6/l4")!.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientX: 9, clientY: 9 })));
    expect(q("parts.sketch-picks.tip")!.textContent).toBe("Rib · line 1");
    await press(pick("f6/l4"));
    await press(pick("f6/l5"));
    expect(parts().dialog!.values["curves"]).toEqual([{ sketch_curve: "f6/l4" }, { sketch_curve: "f6/l5" }]);
    expect(pick("f6/l4")!.dataset["picked"]).toBe("true");
    await press(pick("f6/l5"));
    expect(parts().dialog!.values["curves"]).toEqual([{ sketch_curve: "f6/l4" }]);
    await type(field("curves").querySelector("select")!, String([...field("curves").querySelectorAll("option")].findIndex((o) => o.textContent === "Rib · line 2") - 1));
    expect(parts().dialog!.values["curves"]).toEqual([{ sketch_curve: "f6/l4" }, { sketch_curve: "f6/l5" }]);
    // On faces it picks faces again.
    await type(field("of").querySelector("select")!, "faces");
    expect([parts().dialog!.active, q("parts.sketch-picks")]).toEqual(["faces", null]);
    await clickAt(thing("face", TOP).at);
    expect(parts().dialog!.values["faces"]).toEqual([{ face: "Slab/z1" }]);
  });

  it("K19: a variable fillet takes its edges and then the corner it starts at", async () => {
    const { parts } = await open();
    await clickAt(thing("edge", EDGE).at);
    await click(q("parts.tool.fillet.more"));
    await click(menuItem("Variable fillet"));
    await settle();
    expect(parts().dialog).toMatchObject({ kind: "variable_fillet", active: "start", values: { edges: [{ edge: "Slab/ex01" }] } });
    expect(field("start").textContent).toContain("Pick a corner in the view");
    await clickAt(thing("vertex", /./).at);
    expect(parts().dialog!.values["start"]).toEqual({ vertex: expect.any(String) });
  });
});

describe("the tools", () => {
  it("make what the document can hold, and stand aside while a sketch is drawn", async () => {
    const { parts } = await open();
    // Of the kinds the session does not name there is no tool.
    expect(q("parts.tool.fillet")).not.toBeNull();
    expect(q("parts.tool.revolve")).toBeNull();
    // The list's "+" has the same.
    await click(q("parts.features.new"));
    expect(menuLabels()).toEqual(expect.arrayContaining(["Sketch", "Fillet"]));
    await click(menuItem("Sketch"));
    expect(q("sketch.planes")).not.toBeNull();
    expect(q("parts.tools")).toBeNull();
    await key("Escape");
    expect(parts().sketch).toBeNull();
    await click(q("parts.tool.extrude"));
    await settle();
    // It joins the body there is, with the only sketch as its outline.
    expect(parts().dialog).toMatchObject({ kind: "extrude", feature: null, name: "Extrude 1", values: { profiles: { sketch: "f1", pick: "material" } } });
  });

  it("keep their names in a narrow window: those used least are in a menu, and none is lost", async () => {
    const kinds = ["sketch", "extrude", "revolve", "sweep", "loft", "fillet", "chamfer", "shell", "hole", "linear_pattern", "circular_pattern", "mirror", "boolean", "plane", "axis", "split", "transform", "delete_body", "emboss"];
    const session = { doc: () => fakePart().doc(), help: (topic?: string) => (topic === undefined ? { summary: "", kinds: kinds.map((name) => ({ name, summary: name })) } : helpOf(topic)) };
    const names = () => [...q("parts.tools")!.querySelectorAll("button")].map((b) => b.textContent);
    await openPage(session);
    expect(names()).toEqual(["Sketch", "Extrude", "Revolve", "Sweep", "Loft", "Fillet", "Chamfer", "Shell", "Emboss", "Hole", "Pattern", "Mirror", "Boolean", "Plane", "Bodies", "Measure", "Keys"]);
    await unmountAll();
    vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(898);
    await openPage(session);
    expect(names()).toEqual(["Sketch", "Extrude", "Revolve", "Sweep", "Loft", "Fillet", "Chamfer", "Shell", "Hole", "Pattern", "Mirror", "More", "Measure", "Keys"]);
    await click(q("parts.tool.more"));
    expect(menuLabels()).toEqual(["Emboss", "Boolean", "Plane", "Axis", "Split", "Transform", "Delete body"]);
    await unmountAll();
    vi.spyOn(Element.prototype, "clientWidth", "get").mockReturnValue(642);
    await openPage(session);
    expect(names()).toEqual(["Sketch", "Extrude", "Revolve", "Fillet", "Chamfer", "Hole", "Pattern", "More", "Measure", "Keys"]);
    await click(q("parts.tool.more"));
    expect(menuLabels()).toEqual(["Sweep", "Loft", "Shell", "Emboss", "Mirror", "Boolean", "Plane", "Axis", "Split", "Transform", "Delete body"]);
  });

  it("K23, in part: each shortcut works, the sheet lists them all, and none fires while a field has the focus", async () => {
    const { parts, ui } = await open();
    const text = document.querySelector<HTMLInputElement>("[data-testid='parts.param.value']")!;
    for (const [k, init] of [["E", { shiftKey: true }], ["W", { shiftKey: true }], ["F", { shiftKey: true }], ["?", { shiftKey: true }], ["m", {}], ["f", {}]] as const) await key(k, init, text);
    await settle();
    expect([parts().dialog, ui.get().sheet, ui.get().measure, canvas.fits]).toEqual([null, false, false, 0]);
    await clickAt(thing("edge", EDGE).at);
    await key("F", { shiftKey: true });
    await settle();
    expect(parts().dialog).toMatchObject({ kind: "fillet", values: { edges: [{ edge: "Slab/ex01" }] } });
    await key("Escape");
    await key("E", { shiftKey: true });
    await settle();
    expect(parts().dialog).toMatchObject({ kind: "extrude" });
    await key("Escape");
    await key("?", { shiftKey: true });
    expect(qa("parts.shortcut").map((r) => r.textContent)).toEqual(SHORTCUTS.flatMap((g) => g.keys.map((s) => expect.stringContaining(s.what))));
    const keys = SHORTCUTS.flatMap((g) => g.keys.map((s) => s.keys));
    for (const k of ["Shift+E", "Shift+W", "Shift+F", "F", "N", "M", "B", "O", "Space", "?"]) expect(keys.some((x) => x.split(/[; ]/).includes(k)), k).toBe(true);
  });

  it("K23, in part: a tool's key pressed while a change is on its way opens the tool once it has landed, unless something else was done", async () => {
    let land = (): void => {};
    let held = false;
    const part = fakePart();
    const { store } = await openPage({
      doc: () => part.doc(),
      help: helpOf,
      edit: (p) => (held ? new Promise((done) => (land = () => ((held = false), done({ applied: true, summary: "" })))) : part.edit(p)) as never,
    });
    const parts = () => store.getState().parts;
    const change = async (value: string): Promise<void> => {
      held = true;
      await act(async () => void parts().setParam("light_carrier", parts().doc!.params![0]!.name, value));
      expect(parts().busy).toBe(true);
    };
    await change("6 mm");
    await key("E", { shiftKey: true });
    expect(parts().dialog).toBeNull();
    await act(async () => land());
    await settle();
    expect(parts().dialog).toMatchObject({ kind: "extrude" });
    await key("Escape");
    await change("7 mm");
    await key("E", { shiftKey: true });
    await key("Escape");
    await act(async () => land());
    await settle();
    expect([parts().busy, parts().dialog]).toEqual([false, null]);
  });
});
