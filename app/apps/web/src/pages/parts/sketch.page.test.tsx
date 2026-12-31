// @vitest-environment jsdom
/**
 * Sketch mode on the Parts page, as the interaction checklist asks: K01 to K09,
 * the sketch's half of K29, and with them the last of K22 and K23. The solver
 * is `fakeSketch.ts`; the same with the real one is `app/e2e/parts-sketch.spec.ts`.
 */
import type { PartWriting } from "@rw/contracts";
import { MockRpc } from "@rw/contracts/mock";
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { byTestId as q, allByTestId as qa, unmountAll } from "../../testing/render.tsx";
import type { Step } from "./coedit.ts";
import { fakePart } from "./fakePart.ts";
import { fakeSolver, type FakeSolver } from "./fakeSketch.ts";
import { helpOf } from "./fixtures.ts";
import { browserDoubles, click, clickAt, dragOver, hoverAt, key, openPage, settle, thing, type } from "./pageHarness.tsx";
import { canvas, resetCanvas } from "./previewDouble.ts";
import { SHORTCUTS } from "./shortcuts.ts";
import { sketchFields, type P2, type SketchFields } from "./sketch/model.ts";

vi.mock("../fabricate/previewView.ts", () => import("./previewDouble.ts"));
vi.mock("../../viewport/kernel-source.ts", async (original) => ({ ...(await original<object>()), loadPartMesh: (await import("./slabMeshes.ts")).meshOf }));

beforeEach(() => {
  resetCanvas();
  browserDoubles();
});
afterEach(async () => {
  await unmountAll();
  vi.restoreAllMocks();
});

type Op = Record<string, unknown>;
const point = (id: string, at: P2) => ({ id, type: "point", at });
const line = (id: string, start: string, end: string) => ({ id, type: "line", start, end });
/** A flag 30 mm wide: two level sides, one upright, and one that leans. Its lower left corner is at the origin. */
const FLAG = {
  on: { plane: "xy" },
  entities: [point("p1", [0, 0]), point("p2", [30, 0]), point("p3", [24, 20]), point("p4", [0, 20]), line("l5", "p1", "p2"), line("l6", "p2", "p3"), line("l7", "p3", "p4"), line("l8", "p4", "p1")],
  constraints: [
    { id: "k9", type: "horizontal", of: ["l5"] },
    { id: "k10", type: "horizontal", of: ["l7"] },
    { id: "k11", type: "vertical", of: ["l8"] },
    { id: "k12", type: "coincident", of: ["p1", "origin"] },
  ],
  dimensions: [{ id: "d13", name: "Foot", type: "length", of: ["l5"], value: "30 mm" }],
};

/** The plate with a flag drawn on it, a plane and a mate frame, in a project whose history grows. */
async function open(solver: FakeSolver = fakeSolver()) {
  const part = fakePart();
  part.features = [
    ...part.features,
    { id: "f6", name: "Flag", kind: "sketch", status: "ok", fields: FLAG as never },
    { id: "f7", name: "Shelf", kind: "plane", status: "ok", fields: { offset: "10 mm", of: { plane: "xy" } } as never },
    { id: "f8", name: "Bolt seat", kind: "mate_frame", status: "ok", fields: {} },
  ];
  const steps: Step[] = [];
  const page = await openPage({ doc: () => part.doc(), edit: (p) => part.edit(p), help: helpOf, sketch: (p) => solver.answer(p) });
  const base = new MockRpc().snapshot();
  const push = async (over: { writing?: PartWriting[] } = {}) => {
    await act(async () => page.store.setState((s) => ({ ...s, project: { ...s.project, snapshot: { ...base, ...s.project.snapshot, history: { steps: [...steps], revisions: [] }, ...over } as never } })));
    await settle(200);
  };
  const write = async (origin: Step["origin"], title: string, ops: Op[]) => {
    part.edit({ ops, label: title, allow_errors: true });
    const seq = steps.length + 1;
    steps.push({ seq, id: `s${seq}`, ts: "2026-12-30T10:00:00Z", origin, title, files: [{ path: "parts/plate.part.toml", status: "M" }], model_hash: `w${seq}`, metrics: {} as never });
    await push();
  };
  const parts = () => page.store.getState().parts;
  const sheet = () => page.ui.sketch.get();
  const drawn = (): SketchFields => parts().sketch!.fields!;
  return { ...page, part, solver, write, push, parts, sheet, drawn };
}

const row = (id: string) => qa("parts.feature").find((f) => f.dataset["feature"] === id)!;
const twice = (el: Element) => act(async () => void el.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, cancelable: true })));
const edit = async (id: string) => {
  await twice(row(id));
  await settle();
};
/** Where a place of the sheet is on the canvas. */
const to = (at: P2) => window.__rwParts!.sheet(at)!;
const over = (at: P2) => hoverAt(to(at));
const put = async (at: P2) => {
  await clickAt(to(at));
  await settle(30);
};
const view = () => q("parts.view")!.querySelector("canvas")!;
const curves = (state?: string) => qa("sketch.curve").filter((c) => state === undefined || c.dataset["state"] === state);
const marks = () => qa("sketch.mark").map((m) => m.dataset["type"]);
const names = () => qa("sketch.dimension").map((d) => d.textContent);
const freedom = () => q("sketch.freedom")!.textContent;
const sizes = () => qa("sketch.size") as HTMLInputElement[];
const field = () => q("sketch.field.input") as HTMLInputElement;
const enter = (el: Element) => key("Enter", {}, el);
const plane = (label: string) => qa("sketch.planes.item").find((b) => b.textContent === label)!;
const dims = (f: SketchFields) => f.dimensions.map(({ type: t, of, value }) => ({ type: t, of, value }));

describe("a sketch", () => {
  it("K01: asks for one plane, and takes a default plane, a flat face or a mate frame; the sketch's tools then stand where the feature tools did and the part is dim", async () => {
    const { parts, ui, drawn } = await open();
    await key("S", { shiftKey: true });
    expect(q("sketch.planes")!.textContent).toContain("Pick a flat face of the part, or a plane");
    expect(qa("sketch.planes.item").map((b) => b.textContent)).toEqual(["Top plane, XY", "Front plane, XZ", "Right plane, YZ", "Shelf", "Bolt seat"]);
    // Nothing is drawn before it lies somewhere.
    expect(q("sketch.tool.line")!.getAttribute("aria-disabled")).toBe("true");
    expect(q("parts.view")!.dataset["sketch"]).toBe("placing");
    await click(plane("Front plane, XZ"));
    await settle();
    expect(q("parts.view")!.dataset["sketch"]).toBe("drawing");
    expect(q("sketch.planes")).toBeNull();
    expect(q("sketch.plane")!.textContent).toBe("on the front plane, XZ");
    expect(q("sketch.tools")).not.toBeNull();
    expect(q("parts.tools")).toBeNull();
    // Square on: the front plane is looked at from the front.
    const { dir } = canvas.look!.pose!;
    expect(dir.map((x) => Math.round(x * 100) / 100)).toEqual([0, 0, 1]);
    await key("Escape");
    expect(parts().sketch).toBeNull();
    expect(q("parts.tools")).not.toBeNull();

    await click(q("parts.tool.sketch"));
    await click(plane("Bolt seat"));
    await settle();
    expect(drawn().on).toEqual({ frame: "f8" });
    await click(q("sketch.cancel"));

    // A face, picked in the view after the tool, and one that was picked before it.
    await key("S", { shiftKey: true });
    await clickAt(thing("face", /top/).at);
    await settle();
    expect(drawn().on).toEqual({ face: thing("face", /top/).name });
    expect(q("sketch.plane")!.textContent).toMatch(/^on Slab · top face/);
    await click(q("sketch.cancel"));
    await settle();
    await clickAt(thing("face", /top/).at);
    await key("S", { shiftKey: true });
    await settle();
    expect(q("sketch.planes")).toBeNull();
    expect(drawn().on).toMatchObject({ face: expect.any(String) });
    expect(ui.get().sheet).toBe(false);
  });

  it("K02: Confirm keeps it as one feature and one step; Cancel lets go of what was drawn, and Restore brings it back", async () => {
    const { part, parts, drawn } = await open();
    await edit("f6");
    expect(q("sketch.bar")!.textContent).toContain("Flag");
    await click(q("sketch.tool.circle"));
    await put([10, 8]);
    await put([14, 8]);
    await click(q("sketch.cancel"));
    await settle();
    expect(q("sketch")).toBeNull();
    expect(part.steps).toEqual([]);
    expect(q("sketch.cancelled")!.textContent).toContain("What you drew in Flag was not saved.");
    await click(q("sketch.restore"));
    await settle();
    expect(q("sketch.cancelled")).toBeNull();
    expect(drawn().entities.filter((e) => e.type === "circle")).toMatchObject([{ radius: expect.closeTo(4) }]);

    await click(q("sketch.confirm"));
    await settle();
    expect(part.steps).toEqual(["Change Flag"]);
    expect(q("sketch")).toBeNull();
    expect(parts().feature).toBe("f6");
    const written = sketchFields(part.features.find((f) => f.id === "f6")!.fields!);
    expect(written.entities.map((e) => e.type)).toEqual([...FLAG.entities.map((e) => e.type), "point", "circle"]);

    // A new one is a feature of its own; with nothing done there is nothing to say of it.
    await key("S", { shiftKey: true });
    await click(plane("Top plane, XY"));
    await settle();
    await click(q("sketch.cancel"));
    expect(q("sketch.cancelled")).toBeNull();
    await key("S", { shiftKey: true });
    await click(plane("Top plane, XY"));
    await settle();
    await click(q("sketch.tool.point"));
    await put([5, 5]);
    await key("Enter", { ctrlKey: true });
    await settle();
    expect(part.steps).toEqual(["Change Flag", "Draw Sketch 1"]);
    expect(part.features.at(-1)).toMatchObject({ kind: "sketch", name: "Sketch 1" });
  });

  it("K03: what is drawn shows its size as it grows, and takes typed ones once it is placed; without them it has none", async () => {
    const { drawn, sheet } = await open();
    await key("S", { shiftKey: true });
    await click(plane("Top plane, XY"));
    await settle();
    const shapes: [string, P2[], string, string[]][] = [
      ["line", [[2, 3], [22, 3]], "20 mm", ["Length"]],
      ["rectangle", [[2, 6], [22, 16]], "Width20 mmHeight10 mm", ["Width", "Height"]],
      ["circle", [[30, 10], [35, 10]], "10 mm", ["Diameter"]],
      ["arc", [[2, 20], [12, 20], [7, 25]], "5 mm", ["Radius"]],
      ["slot", [[20, 24], [30, 24], [25, 27]], "Length10 mmWidth6 mm", ["Length", "Width"]],
    ];
    for (const [tool, places, live, fields] of shapes) {
      await click(q(`sketch.tool.${tool}`));
      for (const p of places.slice(0, -1)) await put(p);
      await over(places.at(-1)!);
      expect(q("sketch.live-size")!.textContent, tool).toBe(live);
      await put(places.at(-1)!);
      expect(sizes().map((s) => s.dataset["title"]), tool).toEqual(fields);
      await key("Escape");
      expect(q("sketch.sizes")).toBeNull();
      while (sheet().tool !== "select") await key("Escape");
    }
    // Nothing was typed, so nothing has a size.
    expect(drawn().dimensions).toEqual([]);

    // A number, a number with its unit, and an expression that names a parameter; Tab goes on to the next.
    await click(q("sketch.tool.rectangle"));
    await put([2, 30]);
    await put([10, 36]);
    await key("Tab", {}, view());
    expect(document.activeElement).toBe(sizes()[0]);
    await type(sizes()[0]!, "12");
    await act(async () => sizes()[1]!.focus());
    await settle();
    await type(sizes()[1]!, "0.5 in");
    await enter(sizes()[1]!);
    await settle();
    expect(q("sketch.sizes")).toBeNull();
    expect(document.activeElement).toBe(view());
    expect(drawn().dimensions.map((d) => d.value)).toEqual(["12 mm", "0.5 in"]);
    const [w] = drawn().dimensions[0]!.of;
    const at = (id: string) => drawn().entities.find((e) => e.id === id)!.at as P2;
    const side = drawn().entities.find((e) => e.id === w)!;
    expect(at(side.end!)[0] - at(side.start!)[0]).toBeCloseTo(12);

    await click(q("sketch.tool.circle"));
    await put([30, 30]);
    await put([33, 30]);
    // The first digit goes to the field by itself.
    await key("=", {}, view());
    expect(document.activeElement).toBe(sizes()[0]);
    await type(sizes()[0]!, "= wide * 2");
    await enter(sizes()[0]!);
    await settle();
    expect(q("sketch.size.why")!.textContent).toContain("wide");
    await type(sizes()[0]!, "= params.half");
    await enter(sizes()[0]!);
    await settle();
    expect(drawn().dimensions.at(-1)).toMatchObject({ type: "diameter", value: "= params.half" });
  });

  it("K04: shows how it stands by colour, says what the colours mean, and counts to 0 as the last of it is settled", async () => {
    const fights: { now: string[] | null } = { now: null };
    const { drawn } = await open(fakeSolver({ fights: () => fights.now }));
    await edit("f6");
    expect(q("sketch.legend")!.textContent).toContain("Fully constrained");
    expect(q("sketch.legend")!.textContent).toContain("Under-constrained");
    // Eight numbers, less 2 and 3 for the constraints and 1 for the size.
    expect(freedom()).toBe("Degrees of freedom: 2");
    expect(curves("under")).toHaveLength(4);
    for (const [line_, left] of [["l8", 1], ["l7", 0]] as const) {
      await key("d");
      await put(line_ === "l8" ? [0, 13] : [8, 20]);
      await put(line_ === "l8" ? [-6, 13] : [8, 26]);
      await enter(field());
      await settle();
      expect(freedom()).toBe(`Degrees of freedom: ${left}`);
      expect(curves("under").length === 0).toBe(left === 0);
      await key("Escape");
    }
    expect(curves("full")).toHaveLength(4);
    fights.now = ["k10", "k11"];
    await put([24, 20]);
    await click(q("sketch.tool.point"));
    await put([10, 10]);
    expect(curves("conflict").map((c) => c.dataset["id"])).toEqual(["l7", "l8"]);
    expect(q("sketch.legend")!.textContent).toContain("In conflict");
    expect(drawn().dimensions).toHaveLength(3);
  });

  it("K05: a curve under the pointer shows its own constraints, a switch shows them all, and Delete takes the picked one out", async () => {
    const { drawn } = await open();
    await edit("f6");
    expect(marks()).toEqual([]);
    await over([15, 0]);
    expect(marks()).toEqual(["horizontal"]);
    expect(q("sketch.mark")!.getAttribute("aria-label")).toBe("Horizontal · Line 1");
    await over([0, 9]);
    expect(marks()).toEqual(["vertical"]);
    // They stay while the pointer is on its way to them, and go when it is somewhere else.
    await over([12, 11]);
    await over([14, 10]);
    expect(marks()).toEqual([]);
    await click(q("sketch.marks"));
    expect(marks().toSorted()).toEqual(["coincident", "horizontal", "horizontal", "vertical"]);
    await click(qa("sketch.mark").find((m) => m.dataset["id"] === "k11"));
    expect(curves().find((c) => c.dataset["id"] === "l8")!.dataset["picked"]).toBe("lit");
    await key("Delete");
    await settle();
    expect(drawn().constraints.map((c) => c.id)).toEqual(["k9", "k10", "k12"]);
    expect(freedom()).toBe("Degrees of freedom: 3");
    expect(marks()).not.toContain("vertical");
  });

  it("K06: a constraint takes what is picked before it and what is picked after", async () => {
    const { drawn, sheet } = await open();
    await edit("f6");
    await put([15, 0]);
    await put([8, 20]);
    expect(sheet().picks).toEqual(["l5", "l7"]);
    await click(q("sketch.constrain.equal"));
    await settle();
    expect(drawn().constraints.at(-1)).toMatchObject({ type: "equal", of: ["l5", "l7"] });
    expect(sheet().tool).toBe("select");

    await click(q("sketch.constrain.perpendicular"));
    expect(q("sketch.constrain.perpendicular")!.getAttribute("aria-pressed")).toBe("true");
    await put([27, 10]);
    expect(drawn().constraints.at(-1)!.type).toBe("equal");
    await put([0, 9]);
    expect(drawn().constraints.at(-1)).toMatchObject({ type: "perpendicular", of: ["l6", "l8"] });
    // It stays in hand for the next two, and Escape puts it down.
    expect(sheet().tool).toBe("constrain:perpendicular");
    await key("Escape");
    expect(sheet().tool).toBe("select");
    // With more or other things than it takes, it begins again.
    await put([15, 0]);
    await click(q("sketch.constrain.concentric"));
    expect(sheet()).toMatchObject({ tool: "constrain:concentric", picks: [] });
  });

  it("K07: what a click would be held to is lit and named by the pointer before the click, and Shift leaves it out", async () => {
    const { drawn } = await open();
    await edit("f6");
    const inferred = () => q("sketch.inferred")?.dataset["type"] ?? null;
    const lit = () => [...qa("sketch.curve"), ...qa("sketch.point")].filter((c) => c.dataset["over"] === "true").map((c) => c.dataset["id"]);
    const type_ = () => drawn().constraints.at(-1)!.type;
    await key("l");
    await over([24.2, 20.2]);
    expect([inferred(), lit()]).toEqual(["coincident", ["p3"]]);
    await over([15, 0.2]);
    expect([inferred(), lit()]).toEqual(["midpoint", ["l5"]]);
    await over([8, 0.2]);
    expect([inferred(), lit()]).toEqual(["coincident", ["l5"]]);
    await key("Shift", { shiftKey: true });
    expect([inferred(), lit()]).toEqual([null, []]);
    await act(async () => void window.dispatchEvent(new KeyboardEvent("keyup", { key: "Shift", bubbles: true })));
    expect(inferred()).toBe("coincident");
    await over([5, 8]);
    expect(inferred()).toBeNull();
    // From a free place: level, upright, along another line and square to one.
    const ways: [P2, P2, string][] = [
      [[5, 5], [18, 5.2], "horizontal"],
      [[5, 5], [5.1, 14], "vertical"],
      [[24, 4], [21, 14.05], "parallel"],
      [[14, 8], [24, 11.05], "perpendicular"],
    ];
    for (const [from, at, want] of ways) {
      await put(from);
      await over(at);
      expect(inferred(), want).toBe(want);
      await put(at);
      expect(type_(), want).toBe(want);
      await key("Escape");
      await key("Escape");
      while (drawn().entities.length > FLAG.entities.length) {
        await click(q("sketch.undo"));
        await settle(30);
      }
      await key("l");
    }
    // An arc goes on from a line without a corner.
    await key("a");
    await put([30, 0]);
    await put([40, 10]);
    // Along the foot: the arc about [30, 10].
    await over([37.07, 2.93]);
    expect(inferred()).toBe("tangent");
    await put([37.07, 2.93]);
    expect(drawn().constraints.some((c) => c.type === "tangent" && c.of.includes("l5"))).toBe(true);
    // Shift at the click: a point where it was put, and no more.
    await key("Escape");
    const n = drawn().constraints.length;
    await click(q("sketch.tool.point"));
    await clickAt(to([15, 0.1]), { shiftKey: true });
    await settle();
    expect(drawn().constraints).toHaveLength(n);
  });

  it("K08: D measures what is picked, the click after places the number and opens it, a double-click opens it again, and one that would say too much is offered as driven", async () => {
    const { drawn, sheet } = await open();
    await edit("f6");
    expect(names()).toEqual(["30"]);
    await key("d");
    await put([0, 13]);
    await over([-6, 13]);
    expect(q("sketch.pending")!.textContent).toBe("20");
    await put([-6, 13]);
    expect(document.activeElement).toBe(field());
    expect(field().value).toBe("20 mm");
    await type(field(), "15");
    await enter(field());
    await settle();
    expect(dims(drawn()).at(-1)).toEqual({ type: "length", of: ["l8"], value: "15 mm" });
    expect(drawn().entities.find((e) => e.id === "p4")!.at).toEqual([0, 15]);
    await key("Escape");

    // The foot once more: it has its size, so this one can only show it.
    await key("d");
    await put([22, 0]);
    await put([22, -6]);
    await settle();
    expect(q("sketch.twice")!.textContent).toContain("already sets this size");
    expect(document.activeElement).toBe(q("sketch.twice.driven"));
    await click(q("sketch.twice.driven"));
    await settle();
    expect(drawn().dimensions.at(-1)).toMatchObject({ driven: true });
    expect(drawn().dimensions.at(-1)).not.toHaveProperty("value");
    expect(qa("sketch.dimension").filter((d) => d.dataset["driven"] === "true").map((d) => d.textContent)).toEqual([expect.stringMatching(/^\(.+\)$/)]);
    await key("Escape");

    const foot = () => qa("sketch.dimension").find((d) => d.dataset["id"] === "d13")!;
    await twice(foot());
    expect(field().value).toBe("30 mm");
    await type(field(), "= params.half");
    await enter(field());
    await settle();
    expect(drawn().dimensions[0]).toMatchObject({ name: "Foot", value: "= params.half" });
    expect(foot().getAttribute("aria-label")).toContain("set by params.half");
    // By the keyboard too, and Escape leaves it as it was.
    await key("Enter", {}, foot());
    await type(field(), "99");
    await key("Escape", {}, field());
    expect(q("sketch.field")).toBeNull();
    expect(drawn().dimensions[0]).toMatchObject({ value: "= params.half" });
    expect(sheet().field).toBeNull();
  });

  it("K09: what fights is a list by name; one that is chosen is lit, and the drawing stays as it last solved", async () => {
    const fights = (f: SketchFields) => {
      const both = f.constraints.filter((c) => (c.type === "vertical" && c.of[0] === "l7") || c.id === "k10");
      return both.length === 2 ? both.map((c) => c.id) : null;
    };
    const { drawn } = await open(fakeSolver({ fights }));
    await edit("f6");
    const was = curves().map((c) => c.querySelector("path")!.getAttribute("d"));
    await put([8, 20]);
    await click(q("sketch.constrain.vertical"));
    await settle();
    expect(q("sketch")!.dataset["status"]).toBe("conflict");
    expect(q("sketch.conflicts")!.textContent).toContain("These 2 cannot all hold");
    expect(qa("sketch.conflict").map((c) => c.textContent)).toEqual(["Horizontal · Line 3", "Vertical · Line 3"]);
    expect(curves().map((c) => c.querySelector("path")!.getAttribute("d"))).toEqual(was);
    expect(freedom()).toBe("Degrees of freedom: –");
    await click(qa("sketch.conflict")[1]);
    expect(curves().find((c) => c.dataset["id"] === "l7")!.dataset["picked"]).toBe("lit");
    expect(qa("sketch.mark").filter((m) => m.getAttribute("aria-pressed") === "true").map((m) => m.dataset["type"])).toEqual(["vertical"]);
    await key("Delete");
    await settle();
    expect(q("sketch.conflicts")).toBeNull();
    expect(drawn().constraints.map((c) => c.type)).toEqual(FLAG.constraints.map((c) => c.type));
    // What the solver cannot do at all is said too.
    await put([8, 20]);
    await click(q("sketch.constrain.vertical"));
    await settle();
    await click(q("sketch.conflict.undo"));
    await settle();
    expect(q("sketch")!.dataset["status"]).toBe("under");
  });

  it("moves what is free with the pointer, a frame at a time, and keeps the place it is let go at as one change", async () => {
    const { drawn, sent } = await open();
    await edit("f6");
    const frames = () => sent.filter((s) => s.method === "part.sketch" && s.params["drag"] !== undefined);
    await dragOver(to([24, 20]), to([18, 26]));
    await settle();
    expect(frames().length).toBeGreaterThan(0);
    expect(frames()[0]!.params["drag"]).toMatchObject({ of: "p3" });
    const at = (id: string) => (drawn().entities.find((e) => e.id === id)!.at as P2).map((x) => Math.round(x * 10) / 10);
    expect([at("p3"), at("p4"), at("p1")]).toEqual([[18, 26], [0, 26], [0, 0]]);
    await click(q("sketch.undo"));
    await settle();
    expect(at("p3")).toEqual([24, 20]);
  });

  it("is drawn over the last one by a press beside everything: a box picks what it holds", async () => {
    const { sheet } = await open();
    await edit("f6");
    await dragOver(to([-4, -4]), to([33, 6]), {}, () => expect(q("sketch.box")!.dataset["mode"]).toBe("inside"));
    expect(sheet().picks.toSorted()).toEqual(["l5", "p1", "p2"]);
    await dragOver(to([33, 6]), to([-4, -4]), {}, () => expect(q("sketch.box")!.dataset["mode"]).toBe("touch"));
    expect(sheet().picks).toEqual(expect.arrayContaining(["l5", "l6", "l8"]));
    await key("Delete");
    await settle();
    expect(curves()).toHaveLength(1);
  });

  it("is saved with an outline that is open, and says so", async () => {
    const { part } = await open();
    await key("S", { shiftKey: true });
    await click(plane("Top plane, XY"));
    await settle();
    await key("l");
    await put([2, 3]);
    await put([22, 9]);
    expect(q("sketch.faults")!.textContent).toBe("1 outline is open");
    expect(q("sketch.faults")!.title).toBe("The outline of line 1 is open.");
    await click(q("sketch.confirm"));
    await settle();
    expect(part.features.at(-1)).toMatchObject({ name: "Sketch 1", kind: "sketch" });
  });
});

describe("the last of the items that began elsewhere", () => {
  it("K22: a size of a sketch takes an expression that names a parameter of the part or of the rocket, and says which name it does not know", async () => {
    const { drawn, part } = await open();
    await edit("f6");
    const foot = () => qa("sketch.dimension").find((d) => d.dataset["id"] === "d13")!;
    const say = async (text: string) => {
      await twice(foot());
      await type(field(), text);
      await enter(field());
      await settle();
    };
    await twice(foot());
    expect([...document.querySelectorAll(`#${CSS.escape(field().getAttribute("list")!)} option`)].map((o) => o.getAttribute("value"))).toEqual(["= width", "= half"]);
    await key("Escape", {}, field());
    await say("= params.width - 4 mm");
    expect(drawn().dimensions[0]!.value).toBe("= params.width - 4 mm");
    await say("= rocket.params.tube / 2");
    expect(drawn().dimensions[0]!.value).toBe("= rocket.params.tube / 2");
    // A name of the part may be written alone.
    await say("= half");
    expect(drawn().dimensions[0]!.value).toBe("= params.half");
    await say("= nothing_known");
    expect(q("sketch.field.why")!.textContent).toContain("nothing_known");
    expect(drawn().dimensions[0]!.value).toBe("= params.half");
    await key("Escape", {}, field());
    await click(q("sketch.confirm"));
    await settle();
    expect((part.features.find((f) => f.id === "f6")!.fields as unknown as SketchFields).dimensions[0]!.value).toBe("= params.half");
  });

  it("K23: L, R, C, A, D, T and Q work in a sketch and nowhere else, the sheet lists them with the rest, and none fires in a field", async () => {
    const { sheet, parts, ui } = await open();
    await key("l");
    expect(sheet().tool).toBe("select");
    await edit("f6");
    const TOOLS = { l: "line", r: "rectangle", c: "circle", a: "arc", d: "dimension", t: "trim" };
    for (const [k, tool] of Object.entries(TOOLS)) {
      await key(k);
      expect(sheet().tool, k).toBe(tool);
      expect(q(`sketch.tool.${tool}`)!.getAttribute("aria-pressed")).toBe("true");
    }
    await key("Escape");
    await key("q");
    expect(q("sketch.construction")!.getAttribute("aria-pressed")).toBe("true");
    await key("q");
    // The feature tools' are the part's.
    for (const k of ["E", "W", "F"]) await key(k, { shiftKey: true });
    await settle();
    expect(parts().dialog).toBeNull();

    await twice(qa("sketch.dimension")[0]!);
    for (const k of [...Object.keys(TOOLS), "q", "Delete", " "]) await key(k, {}, field());
    expect(sheet()).toMatchObject({ tool: "select", construction: false });
    await key("Escape", {}, field());

    await key("?", { shiftKey: true });
    expect(ui.get().sheet).toBe(true);
    const listed = qa("parts.shortcut").map((r) => r.textContent!);
    expect(listed).toEqual(SHORTCUTS.flatMap((g) => g.keys.map((s) => expect.stringContaining(s.what))));
    const keys = SHORTCUTS.flatMap((g) => g.keys.map((s) => s.keys)).flatMap((x) => x.split(/[; ]/));
    for (const k of ["L", "R", "C", "A", "D", "T", "Q", "Shift+S", "Shift+E", "Shift+W", "Shift+F", "F", "N", "M", "?"]) expect(keys, k).toContain(k);
  });

  it("K29, the sketch: what was drawn is kept when the part changes, marked out of date, and re-applied or discarded, and the session is told of it", async () => {
    const { write, part, drawn, sent, parts } = await open();
    const told = () => sent.filter((s) => s.method === "part.draft").map((s) => s.params["parts"]);
    await edit("f6");
    expect(told()).toEqual([]);
    await click(q("sketch.tool.circle"));
    await put([10, 8]);
    await put([13, 8]);
    await settle(200);
    expect(told()).toEqual([["plate"]]);

    // The agent moves the flag's far corner and says how high it is.
    const theirs = { entities: FLAG.entities.map((e) => (e.id === "p2" ? { ...e, at: [28, 0] } : e)), dimensions: [{ ...FLAG.dimensions[0]!, value: "28 mm" }] };
    await write("mcp", "Shorten the flag", [{ op: "change_feature", feature: "f6", set: theirs }]);
    expect(q("sketch.stale")!.getAttribute("role")).toBe("alert");
    expect(q("sketch.stale")!.textContent).toContain("Out of date. The agent changed this part while this was open. What you drew is kept.");
    expect(drawn().entities.filter((e) => e.type === "circle")).toHaveLength(1);
    const n = part.steps.length;
    expect((q("sketch.confirm") as HTMLButtonElement).disabled).toBe(true);
    await key("Enter", { ctrlKey: true });
    expect(part.steps).toHaveLength(n);
    // Nothing is drawn on it until it is said what becomes of it.
    await put([20, 8]);
    expect(drawn().entities.filter((e) => e.type === "circle")).toHaveLength(1);

    await click(q("sketch.reapply"));
    await settle(200);
    expect(q("sketch.stale")).toBeNull();
    // Both changes: theirs, and the circle.
    expect(drawn().dimensions[0]).toMatchObject({ value: "28 mm" });
    expect(drawn().entities.filter((e) => e.type === "circle")).toHaveLength(1);

    await write("mcp", "Thicken the slab", [{ op: "change_feature", feature: "f4", set: { distance: "8 mm" } }]);
    await click(q("sketch.discard"));
    await settle();
    expect(q("sketch")).toBeNull();
    expect(sketchFields(part.features.find((f) => f.id === "f6")!.fields!).entities).toHaveLength(FLAG.entities.length);
    expect(told()).toEqual([["plate"], []]);
    // Even then it can be had back.
    expect(q("sketch.restore")).not.toBeNull();
    expect(parts().cancelled).not.toBeNull();
  });
});

