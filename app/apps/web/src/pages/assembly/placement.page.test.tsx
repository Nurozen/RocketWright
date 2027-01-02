// @vitest-environment jsdom
/**
 * Placing a custom part on the Assembly page, over the night-launch rocket and
 * the real preview core. The view itself is a double here: what is clicked in
 * it is told by the test (`mates.test.ts` finds it, the Playwright spec clicks).
 */
import { act } from "react";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { componentRef } from "../../state/index.ts";
import { settleForHistory } from "../../shell/undo.ts";
import { allByTestId, byTestId as q, renderInto, unmountAll } from "../../testing/render.tsx";
import type { AssemblyViewport } from "../../viewport/AssemblyViewport.tsx";
import { browserDoubles, click, settle, type } from "../parts/pageHarness.tsx";
import { componentDoc } from "../components/source.ts";
import { REST_MS } from "./usePlacement.ts";
import { Vector3 } from "three/webgpu";
import type { PartMeshFile, PatchOp, schema } from "@rw/contracts";
import { boxMesh } from "../../viewport/topoFixture.ts";
import { flushProject } from "../../state/dirtyFields.ts";
import { openPlacement } from "./openPlacement.ts";
import { movePart, renamePart } from "./partOps.ts";
import { DONE, litCore, litSession, type LitSession } from "./placementFixture.ts";

type View = Parameters<typeof AssemblyViewport>[0];
const view = vi.hoisted(() => ({ props: null as unknown }));
vi.mock("../../viewport/AssemblyViewport.tsx", () => ({
  AssemblyViewport: (props: unknown) => {
    view.props = props;
    return null;
  },
}));
const { AssemblyWorkspace, ComponentTreeSlot } = await import("./AssemblyPage.tsx");

let core: Awaited<ReturnType<typeof litCore>>;
let s: LitSession;
const seen = () => view.props as View;
const text = (id: string) => q(id)?.textContent?.replace(/\s+/g, " ").trim() ?? null;
const state = () => q("placement")?.dataset["state"];
const doc = (id: string) => componentDoc(s.files(), id)!;
const field = (id: string) => q(`placement.${id}`) as HTMLInputElement;
const key = (k: string, el: Element | Window = window) => act(async () => void el.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true })));
const enter = async (id: string, value: string) => {
  await type(field(id), value);
  await key("Enter", field(id));
  await settle(20);
};
const submit = async () => {
  await click(q("placement.accept"));
  await settle(40);
};
const row = (id: string) => document.querySelector<HTMLElement>(`[data-testid="rail.nav-row"][data-part="${id}"]`);

async function openOn(id: string): Promise<void> {
  await act(async () => s.store.getState().selection.select([componentRef(id)], "tree"));
  await click(q("insp.placement"));
  await settle(20);
}

/** A mesh whose faces have other names. */
const named = (mesh: PartMeshFile, names: Record<string, string>): PartMeshFile => ({ ...mesh, faces: mesh.faces.map((f) => ({ ...f, name: names[f.name] ?? "" })) });

beforeAll(async () => {
  browserDoubles();
  core = await litCore();
});
beforeEach(async () => {
  s = await litSession(core);
  const faces = { read: async (c: string) => s.faces[c] ?? null };
  await renderInto(
    <>
      <ComponentTreeSlot store={s.store} />
      <AssemblyWorkspace store={s.store} glbDeps={{} as never} faces={faces} />
    </>,
  );
  await settle(20);
});
afterEach(unmountAll);

describe("a custom part in the tree", () => {
  it("K27: has a Custom mark that says how it is built, and one that is in no rocket can be placed", async () => {
    expect(allByTestId("tree.custom").filter((m) => m.closest('[data-testid="tree.loose"]') === null)).toHaveLength(3);
    expect(allByTestId("tree.custom")[0]!.textContent).toContain("Custom");
    expect(allByTestId("tree.loose-part").map((r) => r.dataset["part"])).toEqual(["led"]);

    s.list[0]!.state = "failed";
    s.list[0]!.state_message = "The cut leaves nothing.";
    await act(async () => s.store.getState().parts.readList());
    const failed = allByTestId("tree.custom").filter((m) => m.dataset["build"] === "failed");
    expect(failed).toHaveLength(1);
    expect(failed[0]!.title).toContain("The cut leaves nothing.");
  });
});

describe("the placement of a part", () => {
  it("K27: says what it is on, how it fits and what it meets, with the balance beside the rocket", async () => {
    await openOn("carrier");
    expect(q("placement")!.dataset).toMatchObject({ part: "carrier", on: "payload_tube.mid", state: "saved" });
    expect(text("placement.on")).toBe("Clear payload tube · middle");
    expect(field("x").value).toBe("0 mm");
    expect(text("placement.fit")).toContain("Fits, 10 mm sideways to Payload coupler");
    expect(text("placement.interference")).toContain("None");
    expect(text("assembly.interference")).toBe("No interference");
    expect(text("assembly.mass")).toMatch(/^Mass [\d,.]+ g$/);
    expect(seen().stations!.map((o) => o.label)).toEqual(["CG", "CP"]);
    expect([...seen().labelOnly!].sort()).toEqual(["carrier", "chute", "light_strip", "mount", "payload_tube", "sled"]);
    // The view draws the motor in its mount.
    expect(seen().labelNames!.get("mount")).toBe("Motor");
  });

  it("is seen close up in the cut, whole itself with what is on it, and all of the rocket is a button away", async () => {
    await openOn("carrier");
    expect(seen()).toMatchObject({ placing: "carrier" });
    // Closed, there is nothing of it to see.
    expect(seen().state.focus).toBeNull();
    expect(seen().onWhole).toBeUndefined();
    await act(async () => s.store.getState().ui.setView({ section: true }));
    expect(seen().state.focus).toEqual(["carrier", "payload_tube"]);
    // The packed parachute has no inside to show: it is whole as well, and the note says so.
    expect([...seen().state.uncut!].sort()).toEqual(["carrier", "chute", "light_strip"]);
    await act(async () => seen().onWhole!(true));
    expect(seen().state.focus).toBeNull();
    await act(async () => seen().onWhole!(false));
    expect(seen().state.focus).toEqual(["carrier", "payload_tube"]);
    // What it goes on may be anywhere.
    await click(q("placement.on"));
    expect(seen().state.focus).toBeNull();
    await key("Escape");
    await act(async () => seen().onWhole!(true));
    expect(seen().state.focus).toBeNull();
    // The next one is seen close up again, be it the same part.
    await click(q("placement.cancel"));
    await openOn("carrier");
    expect(seen().state.focus).toEqual(["carrier", "payload_tube"]);
    await click(q("placement.cancel"));
    await openOn("sled");
    expect(seen().state.focus).toEqual(["sled", "electronics_bay"]);
    await click(q("placement.cancel"));
    expect(seen()).toMatchObject({ placing: null, state: { focus: null, uncut: [] } });
  });

  it("K27: is picked in the view, shows what it does to the mass, the balance and the stability, and is one step", async () => {
    await openOn("sled");
    await click(q("placement.on"));
    expect(seen().mate!.armed).toBe(true);
    expect(text("placement.picking")).toContain("Electronics sled");
    expect(seen().mate!.skip.has("sled")).toBe(true);
    await act(async () => seen().mate!.onPick({ component: "airframe", frame: "mid" }));
    await settle(20);
    expect(seen().mate!.armed).toBe(false);
    expect(q("placement")!.dataset).toMatchObject({ on: "airframe.mid", state: "edited" });
    // Before it is written: the balance has moved, the shapes are not compared yet, and nothing is in the project.
    expect(text("assembly.cg")).toMatch(/ aft$/);
    expect(text("assembly.stability")).toMatch(/ −0\.\d\d$/);
    expect(q("assembly.interference")!.dataset["tone"]).toBe("wait");
    expect(text("placement.fit")).toContain("Checking");
    expect(s.asked).toEqual([]);
    await enter("x", "-20");
    // Once it stands still, and for where it then is: one question for the two changes.
    await settle(REST_MS + 100);
    expect(s.asked).toHaveLength(1);
    expect(s.asked[0]!.ops.at(-1)).toMatchObject({ value: { to: "airframe.mid", offset: "-20 mm" } });
    await act(async () => s.asked[0]!.answer({ ...DONE, meetings: [{ a: { component: "sled" }, b: { component: "chute" }, how: "overlap", volume: 4e-6 }], fits: [{ a: { component: "sled" }, tube: "airframe", clearance: 0.002 }] }));
    expect(text("placement.fit")).toContain("Fits, 2 mm sideways to Airframe");
    expect(text("placement.interference")).toContain("Overlaps Parachute");
    expect(q("assembly.interference")!.dataset["tone"]).toBe("bad");
    expect(s.steps).toEqual([]);

    await submit();
    expect(s.steps.map((o) => o.label)).toEqual(["Place Electronics sled"]);
    expect(doc("sled")["attach"]).toEqual({ to: "airframe.mid", at: "mid", offset: "-20 mm" });
    expect(q("placement")).toBeNull();
    // What it did stays in the line until something else changes the rocket.
    expect(text("assembly.cg")).toMatch(/ aft$/);
    expect(text("assembly.interference")).toBe("Checking interference");
    await act(async () => void s.solids({ ...DONE, meetings: [{ a: { component: "sled" }, b: { component: "chute" }, how: "overlap", volume: 4e-6 }] }));
    expect(q("assembly.interference")!.dataset["tone"]).toBe("bad");
    expect(text("assembly.interference")).toBe("Electronics sled overlaps Parachute");
  });

  it("K27: says that it does not fit its tube, and that it could not be checked", async () => {
    await openOn("carrier");
    await act(async () => void s.solids({ state: "done", meetings: [], fits: [{ a: { component: "carrier" }, tube: "payload_tube", clearance: -0.0015 }] }, [{ code: "RW-E159", severity: "error", path: "/c/carrier", message: "It is 1.5 mm too wide for the bore." } as never]));
    expect(q("placement.fit")!.dataset["tone"]).toBe("bad");
    expect(text("placement.fit")).toContain("Too wide by 1.5 mm");
    expect(text("assembly.interference")).toBe("1 part does not fit its tube");
    await act(async () => void s.solids({ state: "unavailable" }, [{ code: "RW-W158", severity: "warning", path: "", message: "The CAD worker is not installed." } as never]));
    expect(q("placement.fit")!.dataset["tone"]).toBe("unknown");
    expect(text("placement.interference")).toContain("The CAD worker is not installed.");
    expect(text("assembly.interference")).toBe("Interference not checked");
  });

  it("K26: a placement that is tried and undone leaves the design history alone, and one that is made is one step back", async () => {
    await openOn("carrier");
    await enter("x", "6");
    expect(state()).toBe("edited");
    // Undo with the draft open takes the draft away, and that is all it does.
    await act(async () => void expect(await settleForHistory(s.store, "undo")).toBe(false));
    await settle(20);
    expect(field("x").value).toBe("0 mm");
    expect(state()).toBe("saved");
    expect(s.steps).toEqual([]);

    await enter("x", "6");
    await enter("rotation", "15");
    await enter("x", "8");
    await submit();
    expect(s.steps).toHaveLength(1);
    expect(doc("carrier")["attach"]).toEqual({ to: "payload_tube.mid", at: "mid", offset: "8 mm", spin: "15 deg" });
    await act(async () => void s.restore(1));
    await openOn("carrier");
    expect(field("x").value).toBe("0 mm");
    expect(field("rotation").value).toBe("0°");
  });

  it("goes off the axis, turns end for end and onto a wall by its fields", async () => {
    await openOn("carrier");
    await click(q("placement.more"));
    await enter("z", "2 mm");
    await click(q("placement.flip"));
    await settle(20);
    expect(q("placement.flip")!.getAttribute("aria-pressed")).toBe("true");
    await submit();
    expect(doc("carrier")["mount"]).toEqual({ frame: "mid", on: "payload_tube.mid", offset: { z: "2 mm" }, turn: "180 deg" });

    await openOn("carrier");
    await type(q("placement.on-list") as HTMLSelectElement, "payload_tube.bore");
    await settle(20);
    expect(q("placement.around")).not.toBeNull();
    await type(q("placement.frame") as HTMLSelectElement, "f45");
    await settle(20);
    await submit();
    expect(doc("carrier")["mount"]).toEqual({ frame: "f45", on: "payload_tube.bore" });
  });

  it("is given up with Escape, after the picking is", async () => {
    await openOn("carrier");
    await enter("x", "6");
    await click(q("placement.on"));
    await key("Escape");
    expect(seen().mate!.armed).toBe(false);
    expect(state()).toBe("edited");
    await key("Escape");
    expect(q("placement")).toBeNull();
    expect(s.store.getState().draft.ops).toEqual([]);
    expect(s.steps).toEqual([]);
  });

  it("says why a size does not work, and keeps what is typed", async () => {
    await openOn("carrier");
    await enter("x", "no_such.length");
    expect(state()).toBe("refused");
    expect(text("placement.problem")).toMatch(/no_such/);
    expect(q("placement.findings")).toBeNull();
    // It would leave the rocket without a model: it cannot be placed like that, by the tick or by Enter.
    expect((q("placement.accept") as HTMLButtonElement).disabled).toBe(true);
    await act(async () => void q("placement")!.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })));
    expect(s.steps).toEqual([]);
    await enter("x", "3");
    expect(state()).toBe("edited");
  });
});

describe("only the tick writes a placement", () => {
  const draft = () => s.store.getState().draft;
  const leaving = () => s.store.getState().ui.leaving?.problems ?? null;
  const answer = async (leave: boolean) => {
    await act(async () => s.store.getState().ui.answerLeave(leave));
    await settle(20);
  };
  const shownAt = (id: string) => (seen().evaluated!.components.find((c) => c.id === id) as unknown as { x_fore: number }).x_fore;
  const SLED = ["The placement of Electronics sled is not accepted. Accept or cancel it on the Assembly page."];

  it("P22: leaving the page asks about it, and writes nothing, whether or not it works", async () => {
    for (const offset of ["no_such.length", "6"]) {
      await openOn("sled");
      await enter("x", offset);
      await act(async () => s.store.getState().ui.navigate("components"));
      await settle(20);
      expect(s.steps).toEqual([]);
      expect(leaving()).toEqual(SLED);
      await answer(false);
      expect(s.store.getState().ui.page).toBe("assembly");
      expect(q("placement")!.dataset["state"]).toBe(offset === "6" ? "edited" : "refused");
      await act(async () => s.store.getState().ui.navigate("components"));
      await settle(20);
      await answer(true);
      expect(s.store.getState().ui).toMatchObject({ page: "components", placing: null });
      expect(draft().ops).toEqual([]);
      await act(async () => s.store.getState().ui.navigate("assembly"));
      await settle(20);
    }
    expect(s.steps).toEqual([]);
  });

  it("P22: a click into the agent's pane, which saves what is typed, leaves it as it is", async () => {
    await openOn("sled");
    await enter("x", "6");
    await act(async () => void expect(await flushProject(s.store)).toEqual(SLED));
    expect(s.steps).toEqual([]);
    expect(state()).toBe("edited");
  });

  it("P22, P24: another part's Placement is opened once the person has given this one up, be it out of date or refused", async () => {
    await openOn("sled");
    await enter("x", "no_such.length");
    await act(async () => void openPlacement(s.store, { id: "carrier" }));
    await settle(20);
    expect(leaving()).toEqual(SLED);
    await answer(false);
    expect(q("placement")!.dataset).toMatchObject({ part: "sled", state: "refused" });

    await enter("x", "6");
    await act(async () => s.other([{ op: "add", path: "/c/sled/attach", value: { to: "electronics_bay.mid", at: "mid", offset: "9 mm" } as never }]));
    expect(state()).toBe("stale");
    await act(async () => void openPlacement(s.store, { id: "carrier" }));
    await settle(20);
    expect(leaving()).toEqual(SLED);
    await answer(true);
    expect(q("placement")!.dataset).toMatchObject({ part: "carrier", state: "saved" });
    expect(s.steps).toEqual([]);
    expect((doc("sled")["attach"] as Record<string, unknown>)["offset"]).toBe("9 mm");
  });

  it("P23: Units and a rename leave it open, and it is tried on the rocket as that left it", async () => {
    await click(q("tree.loose-part")!.querySelector("button"));
    await settle(20);
    await key("Escape");
    await act(async () => void s.store.getState().ui.setProjectUnits("in"));
    await settle(40);
    expect(s.steps.map((o) => o.label)).toEqual(["Set units to in"]);
    expect(q("placement")!.dataset).toMatchObject({ part: "led", state: "edited" });
    await enter("x", "0.25");
    await act(async () => renamePart(s.store, "sled", "Avionics"));
    await settle(40);
    expect(state()).toBe("edited");
    expect(draft()).toMatchObject({ stale: false, error: null, previewError: null });
    expect(seen().evaluated!.components.find((c) => c.id === "sled")!.name).toBe("Avionics");
    await submit();
    expect(s.steps.map((o) => o.label)).toEqual(["Set units to in", "Rename Electronics sled", "Place LED light"]);
    expect((doc("led")["attach"] as Record<string, unknown>)["offset"]).toBe("0.25 in");
  });

  it("P23: the part moved or deleted from the tree meanwhile is not put back", async () => {
    await openOn("sled");
    await enter("x", "6");
    await act(async () => movePart(s.store, "sled", { id: "airframe", label: "Airframe", attach: { to: "airframe.mid", at: "mid" } } as never));
    await settle(20);
    expect(s.steps.map((o) => o.label)).toEqual(["Move Electronics sled to Airframe"]);
    expect(state()).toBe("stale");
    await act(async () => s.other([{ op: "remove", path: "/c/sled" }]));
    await settle(20);
    expect(q("placement")).toBeNull();
    expect(draft()).toMatchObject({ ops: [], preview: null });
  });

  it("P27: what was just placed stays there while the next one is tried, though its push is late", async () => {
    await openOn("carrier");
    s.late = 60;
    await enter("x", "20");
    const at = shownAt("carrier");
    await click(q("placement.accept"));
    await settle(10);
    await act(async () => void openPlacement(s.store, { document: "led" }));
    await settle(150);
    expect(q("placement")!.dataset).toMatchObject({ part: "led", state: "edited" });
    expect(shownAt("carrier")).toBeCloseTo(at, 9);
    expect(draft().previewCheck!.mass.cg).toBeCloseTo(core.applyAndCheck({ files: s.files(), ops: draft().ops as PatchOp[] }).check.mass.cg, 9);
  });

  it("P28: nothing of it can be changed or given up while it is being written", async () => {
    await openOn("carrier");
    await enter("x", "6");
    let done = (): void => undefined;
    s.writing = new Promise((r) => (done = r));
    await click(q("placement.accept"));
    expect(state()).toBe("saving");
    expect((q("placement.cancel") as HTMLButtonElement).disabled).toBe(true);
    expect(field("x").matches(":disabled")).toBe(true);
    expect(q("placement.flip")!.matches(":disabled")).toBe(true);
    await key("Escape");
    await act(async () => seen().mate!.onPick({ component: "airframe", frame: "mid" }));
    await settle(20);
    expect(q("placement")).not.toBeNull();
    // Leaving the page waits for it, and has nothing to ask.
    await act(async () => s.store.getState().ui.navigate("components"));
    expect(s.store.getState().ui.page).toBe("assembly");
    await act(async () => done());
    await settle(40);
    expect(leaving()).toBeNull();
    expect(s.store.getState().ui).toMatchObject({ page: "components", placing: null });
    expect(s.steps.map((o) => o.label)).toEqual(["Place Light carrier"]);
    expect(draft().ops).toEqual([]);
  });

  it("P29: it is the same placement when somebody else renames the part", async () => {
    const rename = [{ op: "add", path: "/c/sled/name", value: "Avionics sled" } as never];
    await openOn("sled");
    await enter("x", "6");
    await act(async () => s.other(rename));
    expect(state()).toBe("stale");
    await click(document.querySelector('[data-testid="placement.stale"] button'));
    await settle(20);
    expect(s.steps).toEqual([]);
    expect(state()).toBe("edited");
    await act(async () => s.other([{ op: "add", path: "/c/sled/name", value: "Sled" } as never]));
    await click(q("placement.cancel"));
    expect(draft()).toMatchObject({ ops: [], preview: null });
  });

  it("P30: the line under the rocket says that nothing is compared while it is refused", async () => {
    await openOn("carrier");
    await enter("x", "no_such.length");
    expect(text("assembly.interference")).toBe("Interference not checked");
    expect(q("assembly.interference")!.dataset["tone"]).toBe("unknown");
  });
});

describe("the comparison before the tick", () => {
  it("is asked one at a time, and an answer for where the part no longer is says nothing", async () => {
    await openOn("carrier");
    await enter("x", "6");
    await settle(REST_MS + 100);
    await enter("x", "8");
    await settle(REST_MS + 100);
    expect(s.asked).toHaveLength(1);
    await act(async () => s.asked[0]!.answer(DONE));
    await settle(20);
    expect(text("placement.fit")).toContain("Checking");
    expect(s.asked).toHaveLength(2);
    expect(s.asked[1]!.ops.at(-1)).toMatchObject({ value: { offset: "8 mm" } });
    await act(async () => s.asked[1]!.answer(DONE));
    await settle(20);
    expect(text("placement.fit")).toContain("Fits, 10 mm sideways to Payload coupler");
  });

  it("is not asked of a placement that does not work", async () => {
    await openOn("carrier");
    await enter("x", "no_such.length");
    await settle(REST_MS + 100);
    expect(s.asked).toEqual([]);
    expect(text("placement.interference")).toContain("Not checked");
  });
});

describe("a face of a component", () => {
  const BORE = { name: "aft bore", label: "round face, the aft bore, diameter 59 mm", exact: true, drawn: true, frame: { origin_mm: [200, 29.5, 0], x: [1, 0, 0], z: [0, -1, 0] } };
  const STEP = { name: "aft step", label: "flat face, the aft step, facing +X", exact: true, drawn: false, frame: { origin_mm: [200, 0, 0], x: [0, 1, 0], z: [1, 0, 0] } };

  /** What the session measured: the fixture's nose has this key, and another length or wall of it another one (`[[faces]]` of a lock that has a part there). */
  const MEASURED = { component: "nose", face: "aft bore", key: "be6952f52896ff76a570b61c5f04f777edce3db8208c1cc1f7eb4ff2964e8cb4", pin: "v0.77.0@9f5429a56d39794717010ffa9141cbd9dfb0bf26", frame: { origin: [0.2, 0.0295, 0], x: [1, 0, 0], z: [0, -1, 0] } } satisfies schema.LockedFace;

  it("K27: is picked in the view, shown where the part would go, and written by its lasting name", async () => {
    s.faces["nose"] = { faces: [BORE, STEP, { ...BORE, name: "outer", label: "curved round, the outer", frame: null }] as never, mesh: named(boxMesh([200, 20, -5], [250, 29.5, 5], "nose").mesh, { "nose/y1": "aft bore", "nose/y0": "outer" }), measured: [MEASURED] };
    await openOn("carrier");
    await click(q("placement.on"));
    await settle(20);
    const nose = s.store.getState().project.snapshot!.evaluated!.components.find((c) => c.id === "nose") as never;
    const at = (y: number, ny: number) => seen().mate!.faceOf!(nose, new Vector3(0.22, y, 0), new Vector3(0, ny, 0));
    const target = at(0.0295, 1)!;
    expect(target).toEqual({ component: "nose", frame: "aft bore", face: BORE.label });
    expect(seen().mate!.words(target)).toBe("Nosecone · aft bore");
    expect(seen().mate!.corners!(target)).toHaveLength(18);
    // One that nothing can be mounted on, and no face at all.
    expect(at(0.02, -1)).toBeNull();
    expect(at(0.05, 1)).toBeNull();

    await act(async () => seen().mate!.onPick(target));
    await settle(20);
    expect(q("placement")!.dataset).toMatchObject({ on: "nose.aft bore", face: "true", state: "edited" });
    expect(text("placement.on")).toBe("Nosecone · aft bore");
    const drawn = seen().evaluated!.components.find((c) => c.id === "carrier")! as { x_fore: number; shape: { mount: { status: string } } };
    expect(drawn.shape.mount.status).toBe("current");
    expect(drawn.x_fore).toBeCloseTo(0.2 - 0.14, 9);
    // The preview has the balance too: nothing has to wait for the session.
    expect(s.store.getState().draft).toMatchObject({ previewDeferred: false, previewCheck: expect.objectContaining({ mass: expect.anything() }) });
    expect(seen().mate!.faceAt!.elements.slice(12, 15)).toEqual([0.2, 0.0295, 0]);
    // The one that is not drawn has its name in the list all the same; the one with no frame has not.
    const list = [...(q("placement.on-list") as HTMLSelectElement).options].filter((o) => o.value.startsWith("face:"));
    expect(list.map((o) => o.textContent)).toEqual(["Nosecone · aft bore", "Nosecone · aft step"]);
    await type(q("placement.on-list") as HTMLSelectElement, "face:nose.aft step");
    await settle(20);
    await submit();
    expect(doc("carrier")["mount"]).toEqual({ frame: "mid", on: { component: "nose", face: "aft step", label: STEP.label } });
  });
});

describe("an edit that changes what a custom part is made with", () => {
  it("has the session's numbers, with the part built, and says what is missing until they are there", async () => {
    const saved = text("assembly.mass")!;
    let answer = (): void => undefined;
    s.built = { numbers: { "mass.liftoff": 1.2728, "mass.cg": 0.8911, "stability.liftoff": 4.065 }, answer: new Promise((done) => (answer = done)) };
    await act(async () => void s.store.getState().draft.edit([{ op: "add", path: "/c/sled/params", value: { sled_length: "77 mm" } }], "Length"));
    await settle(20);
    // The core has the sled without its solid, and its numbers are of a rocket without it.
    expect(s.store.getState().draft).toMatchObject({ previewDeferred: true, previewCheck: null });
    expect(text("assembly.mass")).toBe(saved);
    expect(text("assembly.unbuilt")).toBe("Without Electronics sled");
    await act(async () => answer());
    await settle(20);
    expect(text("assembly.mass")).toContain("1,272.8 g");
    expect(text("assembly.stability")).toContain("4.07 cal");
    expect(q("assembly.unbuilt")).toBeNull();
  });
});

describe("a part in a material of the project's library", () => {
  it("has its mass in the preview, and no error that the material is not defined", async () => {
    const shot = s.store.getState().project.snapshot!;
    const evaluated = { ...shot.evaluated!, materials: { ...shot.evaluated!.materials, asa: { density: 1070 } } };
    await act(async () => s.store.setState((now) => ({ ...now, project: { ...now.project, snapshot: { ...shot, evaluated } as never } })));
    const was = shot.check!.mass.liftoff;
    await act(async () => void s.store.getState().draft.edit([{ op: "add", path: "/c/sled/material", value: "asa" }], "Material"));
    await settle(20);
    const { previewCheck } = s.store.getState().draft;
    expect(previewCheck!.diagnostics.filter((d) => d.code === "RW-E063")).toEqual([]);
    expect(Math.abs(previewCheck!.mass.liftoff - was)).toBeGreaterThan(0.001);
  });
});

describe("the rest of the page", () => {
  it("gives a custom part's place and results in the inspector, with the way into Placement", async () => {
    await act(async () => s.store.getState().selection.select([componentRef("carrier")], "tree"));
    const said = text("inspector")!;
    expect(said).toContain("OnClear payload tube · middle");
    expect(said).toContain("Fit in bore10 mm sideways to Payload coupler");
    expect(q("insp.placement")).not.toBeNull();
    await act(async () => s.store.getState().selection.select([componentRef("nose")], "tree"));
    expect(q("insp.placement")).toBeNull();
  });

  it("moves a part that is mounted to another tube, and the mount goes: the model takes one of the two", async () => {
    await act(async () => movePart(s.store, "light_strip", { id: "airframe", label: "Airframe", attach: { to: "airframe.mid", at: "mid" } } as never));
    await settle(20);
    expect(doc("light_strip")["attach"]).toEqual({ to: "airframe.mid", at: "mid" });
    expect(doc("light_strip")["mount"]).toBeUndefined();
  });
});

describe("a part that is not in the rocket", () => {
  it("K27: is shown where it would go, waits for a click, and comes in as one step with a material", async () => {
    await act(async () => s.store.getState().selection.select([componentRef("payload_tube")], "tree"));
    await click(q("tree.loose-part")!.querySelector("button"));
    await settle(20);
    expect(q("placement")!.dataset).toMatchObject({ part: "led", on: "payload_tube.mid", state: "edited" });
    expect(q("placement")!.querySelector("h2")!.textContent).toBe("Place LED light");
    expect(seen().mate!.armed).toBe(true);
    expect((q("placement.material") as HTMLSelectElement).value).toBe("petg");
    expect(seen().evaluated!.components.some((c) => c.id === "led")).toBe(true);
    await act(async () => seen().mate!.onPick({ component: "sled", frame: "fore" }));
    await settle(20);
    await submit();
    expect(s.steps.map((o) => o.label)).toEqual(["Place LED light"]);
    expect(doc("led")).toMatchObject({ type: "part", document: "led", material: "petg", attach: { to: "electronics_bay.mid" }, mount: { on: "sled.fore" } });
    expect(q("tree.loose")).toBeNull();
    expect(row("led")!.querySelector('[data-testid="tree.custom"]')).not.toBeNull();
  });

  it("leaves nothing behind when it is given up", async () => {
    await click(q("tree.loose-part")!.querySelector("button"));
    await settle(20);
    await click(q("placement.cancel"));
    expect(q("placement")).toBeNull();
    expect(s.store.getState().draft.ops).toEqual([]);
    expect(q("tree.loose-part")).not.toBeNull();
  });
});
