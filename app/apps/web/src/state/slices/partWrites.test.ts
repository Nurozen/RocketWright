/** What a change of a custom part does when something else happens before its answer: the next change, another part, another program. */
import { afterEach, describe, expect, it } from "vitest";
import { changedSince, fakePart, needsSlab, type FakePart } from "../../pages/parts/fakePart.ts";
import { entry, fakeSession, helpOf, partsStore } from "../../pages/parts/fixtures.ts";
import { Draft } from "../../pages/parts/sketch/model.ts";
import { flushAll, flushProject, hasUnsavedOnPage, hasUnsavedWork, resetDirtyFields, settleWrites, writesPending } from "../dirtyFields.ts";
import { saveStatus } from "../selectors.ts";

const wait = (ms = 0) => new Promise((r) => setTimeout(r, ms));
afterEach(resetDirtyFields);

/** Two parts that are the same: what a feature is called in one names another in the other. Writes wait while `hold` is on. */
async function open(over: Partial<FakePart> = {}) {
  const plate = fakePart(over);
  const sled = fakePart(over);
  const of = (id: unknown) => (id === "sled" ? sled : plate);
  const held: (() => void)[] = [];
  const world = { hold: false };
  const session = fakeSession({
    "part.list": () => ({ parts: [entry("plate"), entry("sled")] }),
    "part.get": ({ part }) => ({ ...of(part).doc(), part: part as string }),
    "part.edit": (p) => {
      const write = () => ({ ...(of(p["part"]).edit(p) as object), revision: of(p["part"]).doc().revision });
      if (!world.hold || p["dry_run"] === true) return write();
      return new Promise((done, fail) =>
        held.push(() => {
          try {
            done(write());
          } catch (e) {
            fail(e);
          }
        }),
      );
    },
    "part.help": ({ topic }) => helpOf(topic as string | undefined),
    "part.sketch": () => ({ solved: { status: "under", freedom: 1, points: {} } }),
    "part.names": () => ({ names: [] }),
    "part.draft": () => ({}),
  });
  const store = await partsStore(session.client);
  await store.getState().parts.refresh();
  /** Lets the writes that wait go on, and those they start. */
  const through = async () => {
    world.hold = false;
    for (const go of held.splice(0)) go();
    await wait(30);
  };
  const writes = () => session.edits().filter((e) => e["dry_run"] !== true);
  return { ...session, store, plate, sled, world, through, writes, parts: () => store.getState().parts };
}
type World = Awaited<ReturnType<typeof open>>;

/** A round of 2 mm on an edge of the slab, filled in and not accepted. */
async function begin({ parts }: World): Promise<void> {
  await parts().newFeature("fillet");
  parts().setFields({ edges: [{ edge: "Slab/ex02" }], radius: "2 mm" });
  await wait(20);
}
const rounds = (part: FakePart) => part.features.filter((f) => f.kind === "fillet").map((f) => f.name);

describe("a refused change", () => {
  it("is made all the same only on the part it was asked of, and its question goes with that part", async () => {
    const all = await open({ judge: needsSlab });
    const { parts, writes, store, sled } = all;
    await parts().deleteFeature("f4");
    const asked = parts().problem;
    expect(asked?.force).toMatchObject({ part: "plate" });
    parts().show("sled");
    await wait(20);
    expect(parts()).toMatchObject({ open: "sled", problem: null });
    // Nor by a press that came as the other part did.
    store.setState((s) => ({ ...s, parts: { ...s.parts, problem: asked } }));
    expect(await parts().changeAnyway()).toBe(false);
    expect(writes()).toHaveLength(1);
    expect(sled.features).toHaveLength(3);
  });
});

describe("a dialog while it is written", () => {
  it("is not left open on its part as well, to be added a second time, when another part is looked at", async () => {
    const all = await open();
    const { parts, plate, world, through } = all;
    await begin(all);
    world.hold = true;
    const written = parts().acceptDialog();
    await wait();
    parts().show("sled");
    await wait(20);
    await through();
    expect(await written).toBe(true);
    expect(parts().drafts).toEqual({});
    parts().show("plate");
    await wait(20);
    expect(parts().dialog).toBeNull();
    expect(rounds(plate)).toEqual(["Rounded edge", "Fillet 1"]);
  });

  it("is left alone when its part is left and it is refused, with what it was refused for", async () => {
    const all = await open({ judge: (f) => (f.fields?.["radius"] === "2 mm" ? { message: "too large" } : null) });
    const { parts, world, through } = all;
    await begin(all);
    world.hold = true;
    void parts().acceptDialog();
    await wait();
    parts().show("sled");
    await wait(20);
    await through();
    expect(parts()).toMatchObject({ dialog: null, drafts: { plate: { dialog: { name: "Fillet 1", saving: false } } } });
    parts().show("plate");
    await wait(20);
    expect(parts().dialog).toMatchObject({ values: { radius: "2 mm" }, saving: false });
  });

  it("does not take away one that was opened on another part meanwhile", async () => {
    const all = await open();
    const { parts, world, through, plate } = all;
    await begin(all);
    world.hold = true;
    void parts().acceptDialog();
    await wait();
    parts().show("sled");
    await wait(20);
    await parts().editFeature("f4");
    parts().setField("distance", "9 mm");
    await through();
    expect(rounds(plate)).toHaveLength(2);
    expect(parts().dialog).toMatchObject({ part: "sled", feature: "f4", values: { distance: "9 mm" } });
    expect(parts().feature).not.toBe(plate.features.at(-1)!.id);
  });

  it("is neither closed nor changed, and nothing else is opened in its place", async () => {
    const all = await open();
    const { parts, world, through, plate } = all;
    await begin(all);
    world.hold = true;
    void parts().acceptDialog();
    await wait();
    expect(parts().dialog!.saving).toBe(true);
    parts().closeDialog();
    parts().setField("radius", "3 mm");
    await parts().editFeature("f4");
    expect(parts().dialog).toMatchObject({ kind: "fillet", values: { radius: "2 mm" } });
    await through();
    expect(parts().dialog).toBeNull();
    expect(plate.features.at(-1)!.fields).toMatchObject({ radius: "2 mm" });
  });
});

describe("a change of a part that somebody else has changed since it was read", () => {
  const theirs = (part: FakePart, distance: string) => part.edit({ ops: [{ op: "change_feature", feature: "f4", set: { distance } }], label: "agent" });

  it("is not written over theirs: the dialog stays with its values, out of date", async () => {
    const { parts, plate, writes } = await open();
    await parts().editFeature("f4");
    await wait(20);
    parts().setField("distance", "25 mm");
    theirs(plate, "30 mm");
    expect(await parts().acceptDialog()).toBe(false);
    expect(writes()[0]).toMatchObject({ if_revision: "r1" });
    expect(plate.features[1]!.fields).toMatchObject({ distance: "30 mm" });
    expect(parts().dialog).toMatchObject({ stale: true, saving: false, values: { distance: "25 mm" } });
  });

  it("nor is a parameter or a change from the list, and the part is then shown as it is", async () => {
    const { parts, plate } = await open();
    theirs(plate, "30 mm");
    expect(await parts().setParam("plate", "width", "60 mm")).toMatch(/Somebody else changed the part/);
    expect(parts().doc).toMatchObject({ revision: "r2" });
    theirs(plate, "31 mm");
    expect(await parts().deleteFeature("f5")).toBe(false);
    expect(parts().problem).toMatchObject({ title: "Rounded edge was not deleted", messages: [expect.stringMatching(/Somebody else/)] });
    expect(plate.features).toHaveLength(3);
  });

  it("nor a sketch", async () => {
    const { parts, plate } = await open();
    parts().newSketch({ plane: "xy" });
    const d = new Draft(parts().sketch!.fields!);
    d.line(d.point([0, 0]), d.point([5, 0]));
    await parts().draw(d.fields);
    theirs(plate, "30 mm");
    expect(await parts().confirmSketch()).toBe(false);
    expect(plate.features).toHaveLength(3);
    expect(parts().sketch).toMatchObject({ stale: true, saving: false });
  });

  it("is written where only a build of it came to its end meanwhile", async () => {
    const { parts, plate } = await open();
    const { edit, doc } = plate;
    let built = false;
    plate.doc = () => (built ? { ...doc(), revision: "r1b" } : doc());
    plate.edit = (p) => {
      if (p["if_revision"] === "r1") {
        built = true;
        throw changedSince("plate");
      }
      const { if_revision: _, ...rest } = p;
      return edit(rest);
    };
    expect(await parts().deleteFeature("f5")).toBe(true);
    expect(plate.features).toHaveLength(2);
  });
});

describe("a part that is changed while a change of it is on its way", () => {
  it("takes them one after another, the second as the first left it", async () => {
    const { parts, plate, world, through, writes } = await open();
    world.hold = true;
    const one = parts().suppressFeature("f5", true);
    const two = parts().renameFeature("f4", "Base");
    await wait();
    expect(writes()).toHaveLength(1);
    await through();
    expect([await one, await two]).toEqual([true, true]);
    expect(writes()[1]).toMatchObject({ if_revision: "r2" });
    expect(plate.features.map((f) => [f.name, f.status])).toEqual([["Outline", "ok"], ["Base", "ok"], ["Rounded edge", "suppressed"]]);
  });

  it.each<[string, (w: World) => Promise<unknown>]>([
    ["a deleted feature", ({ parts }) => parts().deleteFeature("f5")],
    ["an accepted dialog", async (w) => (await begin(w), (w.world.hold = true), w.parts().acceptDialog())],
    ["a new part", ({ parts }) => parts().create("Clip")],
    ["a deleted part", ({ parts }) => parts().remove("sled")],
  ])("is waited for before the history is moved: %s", async (_, change) => {
    const all = await open();
    all.world.hold = true;
    void change(all);
    await wait(40);
    expect(writesPending()).toBe(true);
    let over = false;
    const waited = settleWrites().then(() => (over = true));
    await wait(5);
    expect(over).toBe(false);
    await all.through();
    await waited;
    expect(writesPending()).toBe(false);
  });
});

describe("a dialog that comes back to a rolled back part", () => {
  it("has the bar after the nearest feature that is left there, and not where the part that was looked at meanwhile would have it", async () => {
    const { parts, plate, sled } = await open();
    sled.features = [{ ...sled.features[0]!, id: "s1" }];
    parts().rollTo("f4");
    await parts().newFeature("fillet");
    parts().setField("radius", "2 mm");
    parts().show("sled");
    await wait(20);
    plate.edit({ ops: [{ op: "delete_feature", feature: "f4" }], label: "agent" });
    parts().show("plate");
    await wait(20);
    expect(parts()).toMatchObject({ bar: "f1", dialog: { stale: true } });
  });
});

describe("a feature or a sketch that is open", () => {
  const line = async ({ parts }: World) => {
    parts().newSketch({ plane: "xy" });
    const d = new Draft(parts().sketch!.fields!);
    d.line(d.point([0, 0]), d.point([5, 0]));
    await parts().draw(d.fields);
  };

  it.each<[string, (w: World) => Promise<void>, string]>([
    ["a dialog", begin, "Fillet 1"],
    ["a sketch", line, "Sketch 1"],
  ])("is unsaved work of the project, and not of the page, open or left open: %s", async (_, start, name) => {
    const all = await open();
    const { store, parts, writes } = all;
    expect(hasUnsavedWork(store.getState())).toBe(false);
    expect(saveStatus(store.getState())).toMatchObject({ label: "Saved" });
    await start(all);
    for (const at of ["plate", "sled"]) {
      parts().show(at);
      await wait(20);
      expect(hasUnsavedWork(store.getState())).toBe(true);
      expect(hasUnsavedOnPage(store.getState())).toBe(false);
      // The header's word for it.
      expect(saveStatus(store.getState())).toMatchObject({ label: expect.stringMatching(/Modified/) });
      expect(await flushAll(store)).toEqual([`${name} on Plate is not saved. Accept or cancel it on the Parts page.`]);
      // What is only typed can be written for the person; this cannot.
      expect(await flushProject(store)).toEqual([]);
    }
    expect(writes()).toEqual([]);
    parts().show("plate");
    await wait(20);
    parts().closeDialog();
    parts().cancelSketch();
    expect(hasUnsavedWork(store.getState())).toBe(false);
  });

  it("is no unsaved work before anything was given", async () => {
    const { store, parts } = await open();
    await parts().editFeature("f4");
    expect(hasUnsavedWork(store.getState())).toBe(false);
    expect(await flushAll(store)).toEqual([]);
  });
});

describe("the parts with unsaved work", () => {
  it("are told again once the window is back in a project it had left, whose session has forgotten them", async () => {
    const all = await open();
    const told = () => all.sent.filter((s) => s.method === "part.draft").map((s) => s.params["parts"]);
    const back = (subscriptionId: string) => all.store.setState((s) => ({ ...s, project: { ...s.project, subscriptionId } }));
    back("sub-1");
    await begin(all);
    await all.parts().tellDrafts();
    await all.parts().tellDrafts();
    expect(told()).toEqual([["plate"]]);
    // A close that the app server refused: the same window, connection and dialog, and a subscription of its own.
    back("sub-2");
    await all.parts().tellDrafts();
    expect(told()).toEqual([["plate"], ["plate"]]);
  });
});
