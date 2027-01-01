/** The features part of the slice: what is asked of the session and when, and what stays true when the part changes underneath. */
import { describe, expect, it } from "vitest";
import { fakePart, needsSlab, type FakePart } from "../../pages/parts/fakePart.ts";
import { entry, fakeSession, helpOf, partsStore } from "../../pages/parts/fixtures.ts";

const wait = (ms = 0) => new Promise((r) => setTimeout(r, ms));

async function open(part: FakePart = fakePart(), help: (topic?: string) => unknown = helpOf) {
  const session = fakeSession({
    "part.list": () => ({ parts: [entry("plate")] }),
    "part.get": () => part.doc(),
    "part.edit": (p) => part.edit(p),
    "part.help": ({ topic }) => help(topic as string | undefined),
  });
  const store = await partsStore(session.client);
  await store.getState().parts.refresh();
  return { ...session, store, part, parts: () => store.getState().parts };
}

describe("rolling back", () => {
  it("asks for the part with the later features off, once for each place, and never writes", async () => {
    const { parts, edits, part } = await open();
    parts().rollTo("f1");
    expect(parts()).toMatchObject({ bar: "f1", rolling: true, rolled: null });
    await wait();
    expect(edits()).toEqual([{ projectId: "p", part: "plate", ops: [{ op: "suppress_feature", feature: "f4" }, { op: "suppress_feature", feature: "f5" }], dry_run: true, allow_errors: true }]);
    expect(parts()).toMatchObject({ rolling: false, rolled: { after: "f1", meshes: [] } });
    parts().rollTo("f1");
    // After the last feature is the end: nothing to ask.
    parts().rollTo("f5");
    expect(parts()).toMatchObject({ bar: null, rolled: null });
    expect(edits()).toHaveLength(1);
    expect(part.steps).toEqual([]);
  });

  it("keeps its place when the feature it stood after is deleted", async () => {
    const { parts } = await open();
    parts().rollTo("f4");
    await wait();
    expect(await parts().deleteFeature("f4")).toBe(true);
    expect(parts().bar).toBe("f1");
    expect(await parts().deleteFeature("f1")).toBe(true);
    expect(parts().bar).toBe("");
  });

  it("says so and goes back to the end when the part cannot be rolled back", async () => {
    const part = fakePart();
    const { parts } = await open(part);
    part.edit = () => {
      throw new Error("the worker stopped");
    };
    parts().rollTo("f1");
    await wait();
    expect(parts()).toMatchObject({ bar: null, rolled: null, problem: { messages: ["the worker stopped"] } });
  });
});

describe("a dialog", () => {
  it("tries only the last of several values, and the later features are off while it does", async () => {
    const { parts, edits } = await open();
    await parts().editFeature("f4");
    await wait(20);
    const before = edits().length;
    for (const d of ["5 mm", "6 mm", "7 mm"]) parts().setField("distance", d);
    await wait(200);
    expect(edits().slice(before)).toMatchObject([{ dry_run: true, ops: [{ op: "change_feature", feature: "f4", set: { distance: "7 mm" } }, { op: "suppress_feature", feature: "f5" }] }]);
    expect(parts().dialog).toMatchObject({ asking: false, result: { meshes: [{ key: "slab7" }] } });
  });

  it("stays with what was typed when another program saved the part's file in the same moment", async () => {
    const part = fakePart();
    const { parts } = await open(part);
    await parts().editFeature("f4");
    await wait(20);
    parts().setField("distance", "7 mm");
    const { edit } = part;
    part.edit = (p) => {
      if (p["dry_run"] === true) return edit(p);
      edit({ ops: [{ op: "rename_feature", feature: "f5", name: "Round" }], label: "Rename" });
      return { applied: false, summary: "", model_hash: "h2" };
    };
    expect(await parts().acceptDialog()).toBe(false);
    expect(parts().problem).toMatchObject({ title: "Slab was not saved", messages: [expect.stringContaining("Another program saved")] });
    expect(parts().dialog).toMatchObject({ stale: true, values: { distance: "7 mm" } });
  });

  it("asks nothing while something is missing", async () => {
    const { parts, edits } = await open();
    await parts().newFeature("fillet", []);
    await wait(20);
    expect(edits().filter((e) => (e["ops"] as { op: string }[]).some((o) => o.op === "add_feature"))).toEqual([]);
    expect(parts().dialog).toMatchObject({ asking: false, result: null, active: "edges" });
    expect(await parts().acceptDialog()).toBe(false);
    expect(parts().dialog!.pressed).toBe(true);
    // Something of a kind it does not take leaves it as it was.
    expect(parts().giveTopo([{ kind: "vertex", body: "f4", index: 0, name: "Slab/v000" }], true)).toBe(false);
    expect(parts().giveTopo([{ kind: "edge", body: "f4", index: 0, name: "Slab/ex01" }], true)).toBe(true);
    await wait(200);
    expect(parts().dialog).toMatchObject({ made: "f10", values: { edges: [{ edge: "Slab/ex01" }] } });
  });

  it("follows the part when it is changed elsewhere and nothing was typed, and closes when its feature is gone", async () => {
    const { parts, part } = await open();
    await parts().editFeature("f5");
    await wait(20);
    part.edit({ ops: [{ op: "change_feature", feature: "f4", set: { distance: "8 mm" } }], label: "agent" });
    await parts().refresh();
    await wait(50);
    expect(parts().dialog!.base!.meshes[0]!.key).toBe("slab8");
    // Its own fields too.
    part.edit({ ops: [{ op: "change_feature", feature: "f5", set: { radius: "1 mm" } }], label: "agent" });
    await parts().refresh();
    expect(parts().dialog!.values).toMatchObject({ radius: "1 mm" });
    part.edit({ ops: [{ op: "delete_feature", feature: "f5" }], label: "agent" });
    await parts().refresh();
    expect(parts().dialog).toBeNull();
  });

  it("goes out of date when the part is changed under something typed, and tries and writes nothing until it is re-applied", async () => {
    const { parts, part, edits } = await open();
    await parts().editFeature("f5");
    parts().setField("radius", "2 mm");
    await wait(200);
    part.edit({ ops: [{ op: "change_feature", feature: "f5", set: { radius: "3 mm", overflow: "roll_past" } }], label: "agent" });
    await parts().refresh();
    const asked = edits().length;
    expect(parts().dialog).toMatchObject({ stale: true, base: null, result: null, values: { radius: "2 mm" } });
    parts().setField("radius", "2.5 mm");
    expect(await parts().acceptDialog()).toBe(false);
    await wait(200);
    expect(edits()).toHaveLength(asked);

    // Re-applied it takes what the other changed, but for what the person typed over.
    parts().reapplyDialog();
    await wait(50);
    expect(parts().dialog).toMatchObject({ stale: false, asking: false, values: { radius: "2.5 mm", overflow: "roll_past" }, result: { bodies: 1 } });
    expect(await parts().acceptDialog()).toBe(true);
    expect(part.features.find((f) => f.id === "f5")!.fields).toMatchObject({ radius: "2.5 mm", overflow: "roll_past" });
  });

  it("is up to date again when the other's change is taken back, and is a new feature when its own was deleted", async () => {
    const { parts, part } = await open();
    await parts().editFeature("f5");
    parts().setField("radius", "2 mm");
    const doc = part.doc;
    const before = doc();
    part.edit({ ops: [{ op: "delete_feature", feature: "f5" }], label: "agent" });
    await parts().refresh();
    expect(parts().dialog).toMatchObject({ stale: true, feature: "f5" });
    part.doc = () => before;
    await parts().refresh();
    expect(parts().dialog).toMatchObject({ stale: false, feature: "f5", values: { radius: "2 mm" } });
    part.doc = doc;
    await parts().refresh();
    parts().reapplyDialog();
    await wait(50);
    expect(parts().dialog).toMatchObject({ stale: false, feature: null, name: "Rounded edge", values: { radius: "2 mm" } });
    expect(await parts().acceptDialog()).toBe(true);
    expect(part.features.at(-1)).toMatchObject({ kind: "fillet", name: "Rounded edge", fields: { radius: "2 mm" } });
  });

  it("is not opened for a kind that needs what it cannot ask for", async () => {
    const weave = { summary: "", schema: { title: "Weave", properties: { kind: {}, warp_threads: { type: "array", items: {} } }, required: ["kind", "warp_threads"] } };
    const { parts } = await open(fakePart(), () => weave);
    await parts().newFeature("weave");
    expect(parts().dialog).toBeNull();
    expect(parts().problem).toEqual({ title: "A weave cannot be made in a dialog", messages: ["It needs what a dialog has no way to ask for: warp threads."], hint: "Ask the agent to add it." });
  });

  it("offers what a lost edge could be instead only as the session names it", async () => {
    const lost = { kind: "edge", name: "Slab/ex01", candidates: [{ name: "Slab/ex11", label: "the back edge" }] };
    const { parts } = await open(fakePart({ judge: (f) => (f.kind === "fillet" && JSON.stringify(f.fields).includes("ex01") ? { message: "1 edge is gone", lost: [lost as never] } : null) }));
    await parts().editFeature("f5");
    await wait(20);
    expect(parts().dialog).toMatchObject({ said: { text: "1 edge it was made on is no longer there.", lost: [lost] }, values: { edges: [{ edge: "Slab/ex01" }] } });
  });
});

describe("a change that would break others", () => {
  it("is refused with what it would break, and made when the person says so", async () => {
    const { parts, part } = await open(fakePart({ judge: needsSlab }));
    expect(await parts().deleteFeature("f4")).toBe(false);
    const { problem } = parts();
    expect(problem).toMatchObject({ title: "Slab was not deleted", messages: ["It would leave a feature broken.", "Rounded edge: 1 edge it was made on is no longer there."] });
    expect(part.features).toHaveLength(3);
    const { title, ops, label } = problem!.force!;
    expect(await parts().change(title, ops, label, true)).toBe(true);
    expect(part.features.map((f) => [f.id, f.status])).toEqual([["f1", "ok"], ["f5", "failed"]]);
  });
});
