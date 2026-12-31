/** The open sketch over a fake session: what it is asked, what is written, and what becomes of an answer that comes too late. */
import type { schema } from "@rw/contracts";
import { describe, expect, it } from "vitest";
import { fakePart } from "../../pages/parts/fakePart.ts";
import { fakeSolver } from "../../pages/parts/fakeSketch.ts";
import { entry, fakeSession, partsStore, refused } from "../../pages/parts/fixtures.ts";
import { Draft, emptySketch, type P2, type SketchFields } from "../../pages/parts/sketch/model.ts";
import type { AppStore } from "../store.ts";

const slice = (store: AppStore) => store.getState().parts;
const settled = (ms = 0) => new Promise((r) => setTimeout(r, ms));

async function open(over: { edit?: (p: Record<string, unknown>) => unknown; sketch?: (p: Record<string, unknown>) => unknown; bare?: boolean } = {}) {
  const part = fakePart();
  if (over.bare === true) part.features = [];
  const solver = fakeSolver();
  const revised = (out: unknown) => ({ ...(out as object), revision: part.doc().revision });
  const session = fakeSession({
    "part.list": () => ({ parts: [entry("plate"), entry("sled")] }),
    "part.get": ({ part: id }) => ({ ...part.doc(), part: id as string }),
    "part.edit": (p) => (over.edit === undefined ? revised(part.edit(p)) : over.edit(p)),
    "part.sketch": (p) => (over.sketch === undefined ? solver.answer(p) : over.sketch(p)),
    "part.names": () => ({ names: [] }),
    "part.draft": () => ({}),
  });
  const store = await partsStore(session.client);
  await slice(store).refresh();
  return { ...session, part, solver, store, parts: () => slice(store), solves: () => session.sent.filter((s) => s.method === "part.sketch") };
}
const withLine = (f: SketchFields, a: P2, b: P2): SketchFields => {
  const d = new Draft(f);
  d.line(d.point(a), d.point(b));
  return d.fields;
};

describe("the open sketch", () => {
  it("asks by the newest drawing, and drops the answer to one before it", async () => {
    const waiting: ((v: unknown) => void)[] = [];
    const { parts } = await open({ sketch: () => new Promise((r) => waiting.push(r)) });
    parts().newSketch({ plane: "xy" });
    const one = withLine(parts().sketch!.fields!, [0, 0], [5, 0]);
    void parts().draw(one);
    void parts().draw(withLine(one, [0, 9], [5, 9]));
    const answer = (y: number) => ({ solved: { status: "under", freedom: y, points: {} } });
    waiting[1]!(answer(8));
    await settled();
    waiting[0]!(answer(4));
    await settled();
    expect(parts().sketch!.solved).toMatchObject({ freedom: 8 });
    expect(parts().sketch!.asking).toBe(false);
    expect(parts().sketch!.past).toHaveLength(2);
  });

  it("leaves out what was only inferred where the rest already says it", async () => {
    const { parts } = await open();
    parts().editSketch("f1");
    const d = new Draft(emptySketch({ plane: "xy" }));
    const line = d.line(d.point([0, 0]), d.point([10, 0]));
    const [a, b] = d.fields.entities.map((e) => e.id) as [string, string];
    const [said, again] = [d.constrain("fix", b), d.constrain("coincident", a, "origin")];
    const twice = d.constrain("horizontal", line);
    await parts().draw(d.fields, [twice]);
    expect(parts().sketch!.fields!.constraints.map((c) => c.id)).toEqual([said, again]);
    expect(parts().sketch!.solved!.status).toBe("full");
  });

  it("sends one frame of a drag at a time, the last for where the pointer is by then, and asks again while it is not there yet", async () => {
    const waiting: { to: P2; answer: (more?: boolean) => void }[] = [];
    const solver = fakeSolver();
    const { parts } = await open({ sketch: (p) => (p["drag"] === undefined ? solver.answer(p) : new Promise((r) => waiting.push({ to: (p["drag"] as { to: P2 }).to, answer: (more = false) => r({ solved: { ...solver.answer(p).solved, drag: { at: [0, 0], reached: !more, more } } }) }))) });
    parts().editSketch("f1");
    const d = new Draft(emptySketch({ plane: "xy" }));
    const p = d.point([0, 0]);
    await parts().draw(d.fields);
    void parts().drag({ of: p, from: [0, 0], to: [1, 0] });
    void parts().drag({ of: p, from: [0, 0], to: [2, 0] });
    void parts().drag({ of: p, from: [0, 0], to: [3, 0] });
    await settled();
    expect(waiting.map((w) => w.to)).toEqual([[1, 0]]);
    waiting[0]!.answer();
    await settled();
    expect(waiting.map((w) => w.to)).toEqual([[1, 0], [3, 0]]);
    waiting[1]!.answer(true);
    await settled();
    expect(waiting.map((w) => w.to)).toEqual([[1, 0], [3, 0], [3, 0]]);
    const done = parts().drag(null);
    waiting[2]!.answer();
    await done;
    expect(parts().sketch!.fields!.entities[0]!.at).toEqual([3, 0]);
    expect(parts().sketch!.dragged).toBeNull();
    parts().undoDraw();
    expect(parts().sketch!.fields!.entities[0]!.at).toEqual([0, 0]);
  });

  it("does the first sketch of a part with a tool that is only tried, and gives the answer the drawing's own ids", async () => {
    const asked: Record<string, unknown>[] = [];
    const { parts, solves } = await open({
      bare: true,
      edit: (p) => {
        asked.push(p);
        const [add] = p["ops"] as [{ feature: SketchFields }];
        const ids = Object.fromEntries(add.feature.entities.map((e, i) => [`Sketch 1/${e.id}`, `x${i + 1}`]));
        return { applied: false, summary: "", ids, sketches: [{ solved: { status: "under", freedom: 5, free: ["x1", "x3", "x9"], points: { x1: [1, 1], x2: [6, 1], x9: [0, 0] }, rules: {}, regions: { closed: [{ outer: ["x9"] }], faults: [{ what: "open", curves: ["x3"], message: "the loop of x3 is not closed" }] } } }] };
      },
    });
    parts().newSketch({ plane: "xy" });
    await parts().draw(withLine(parts().sketch!.fields!, [0, 0], [5, 0]));
    expect(solves()).toEqual([]);
    expect(asked).toHaveLength(1);
    expect(asked[0]).toMatchObject({ dry_run: true });
    const { fields, solved } = parts().sketch!;
    const [a, b, line] = fields!.entities.map((e) => e.id);
    expect(solved).toMatchObject({ freedom: 5, free: [a, line], points: { [a!]: [1, 1], [b!]: [6, 1] }, regions: { closed: [], faults: [{ curves: [line], message: `the loop of ${line} is not closed` }] } });
    expect(fields!.entities[0]!.at).toEqual([1, 1]);
    expect(fields!.entities).toHaveLength(3);
  });

  it("a tool's answer is the drawing, as one change; one that is refused says why and changes nothing", async () => {
    let answer: unknown = refused(["the lines do not meet"]);
    const { parts, edits } = await open({ edit: () => answer });
    parts().editSketch("f1");
    await settled();
    const was = parts().sketch!.fields;
    expect(await parts().applyTool({ do: "fillet", of: ["l1", "l2"], radius: "2 mm" })).toBe(false);
    expect(parts().sketch!.error!.text).toBe("The lines do not meet.");
    expect(parts().sketch!.fields).toEqual(was);
    const made = withLine(emptySketch({ plane: "xy" }), [0, 0], [4, 4]);
    answer = { applied: false, summary: "", sketches: [{ sketch: { kind: "sketch", ...made }, notes: ["The size went with the corner."], solved: { status: "under", freedom: 4, points: {} } as schema.PartSketchSolved }] };
    expect(await parts().applyTool({ do: "trim", of: "c3", at: [1, 1] })).toBe(true);
    expect(parts().sketch).toMatchObject({ fields: { entities: made.entities }, notes: ["The size went with the corner."], error: null });
    // The drawing goes along, so nothing had to be saved before it.
    expect((edits().at(-1)!["ops"] as { op: string }[]).map((o) => o.op)).toEqual(["change_feature", "sketch_tool"]);
    parts().undoDraw();
    expect(parts().sketch!.fields!.entities).toEqual(was!.entities);
  });

  it("is written as what changed, and with a feature broken only when that is asked for", async () => {
    let refuse = true;
    const { parts, edits } = await open({ edit: (p) => (refuse && p["allow_errors"] !== true ? { ...refused(["a feature would fail"]), refused: { reason: "feature_errors", messages: [] }, features: [{ id: "f4", name: "Slab", kind: "extrude", status: "failed", change: "changed", was: "ok", message: "it has no closed region" }] } : { applied: true, summary: "", model_hash: "h2", features: [] }) });
    parts().editSketch("f1");
    await parts().draw(withLine(parts().sketch!.fields!, [50, 0], [55, 0]));
    expect(await parts().confirmSketch()).toBe(false);
    expect(parts().sketch!.refused).toMatchObject({ force: true, would: [expect.stringContaining("Slab")] });
    refuse = false;
    expect(await parts().confirmSketch(true)).toBe(true);
    expect(parts().sketch).toBeNull();
    const last = edits().at(-1)! as { ops: { set: object }[]; label: string; allow_errors?: boolean };
    expect(last).toMatchObject({ label: "Change Outline", allow_errors: true });
    expect(Object.keys(last.ops[0]!.set)).toEqual(["entities"]);
  });

  it("is left alone on another tab, and is there again with what was drawn", async () => {
    const { parts } = await open();
    parts().editSketch("f1");
    await parts().draw(withLine(parts().sketch!.fields!, [50, 0], [55, 0]));
    const drawn = parts().sketch!.fields;
    parts().show("sled");
    await settled();
    expect(parts().sketch).toBeNull();
    parts().show("plate");
    await settled(20);
    expect(parts().sketch!.fields).toEqual(drawn);
  });

  it("is no news to what is opened next: the part is read with it in only a moment later", async () => {
    const { parts, part } = await open();
    parts().newSketch({ plane: "xy" });
    await parts().draw(withLine(parts().sketch!.fields!, [0, 0], [5, 0]));
    // Something else asks for the part while this is written, so its own reading is overtaken.
    const written = parts().confirmSketch();
    await settled();
    const news = parts().refresh();
    parts().editSketch("f1");
    const line = withLine(parts().sketch!.fields!, [50, 0], [55, 0]);
    void parts().draw(line);
    await Promise.all([written, news]);
    await settled(20);
    expect(part.steps).toEqual(["Draw Sketch 1"]);
    expect(parts().doc!.features.at(-1)!.name).toBe("Sketch 1");
    expect(parts().sketch).toMatchObject({ stale: false, feature: "f1" });
    // Somebody else's is.
    part.edit({ ops: [{ op: "rename_feature", feature: "f4", name: "Base" }], label: "Rename" });
    await parts().refresh();
    expect(parts().sketch!.stale).toBe(true);
  });
});
