/** The open sketch over a fake session: what it is asked, what is written, and what becomes of an answer that comes too late. */
import { describe, expect, it } from "vitest";
import { fakePart } from "../../pages/parts/fakePart.ts";
import { fakeSolver } from "../../pages/parts/fakeSketch.ts";
import { entry, fakeSession, partsStore, refused } from "../../pages/parts/fixtures.ts";
import { Draft, emptySketch, type P2, type SketchFields } from "../../pages/parts/sketch/model.ts";
import { RpcCallError } from "../rpc.ts";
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
    const { parts } = await open({ sketch: (p) => new Promise((r) => (p["place"] === true ? undefined : waiting.push(r))) });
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

  it("has the axes worked out by a call of its own, on opening and when the plane or the part is another, and solves meanwhile", async () => {
    const waiting: { on: unknown; end: (e?: Error) => void }[] = [];
    const solver = fakeSolver();
    const { parts, part, store } = await open({
      sketch: (p) => {
        const on = (p["sketch"] as SketchFields).on;
        if (p["place"] !== true) return { ...solver.answer(p), frame: undefined };
        return new Promise((r, no) => waiting.push({ on, end: (e) => (e === undefined ? r(solver.answer(p)) : no(e)) }));
      },
    });
    const planes = () => waiting.map((w) => w.on);
    parts().newSketch({ face: "Slab/z1" });
    expect(planes()).toEqual([{ face: "Slab/z1" }]);
    await parts().draw(withLine(parts().sketch!.fields!, [0, 0], [5, 0]));
    expect(parts().sketch).toMatchObject({ solved: { freedom: 4 }, asking: false, frame: null, apart: null });
    // It is asked once for a plane, without the drawing, and not for what is drawn on it.
    expect(planes()).toHaveLength(1);
    waiting[0]!.end();
    await settled();
    expect(parts().sketch!.frame).toMatchObject({ origin_mm: [0, 0, 4], normal: [0, 0, 1] });

    // On another plane the axes there were are wrong at once; an answer for the one before is too late.
    parts().sketchOn({ plane: "xz" });
    expect(parts().sketch!.frame).toBeNull();
    parts().undoDraw();
    expect(planes()).toEqual([{ face: "Slab/z1" }, { plane: "xz" }, { face: "Slab/z1" }]);
    waiting[1]!.end();
    await settled();
    expect(parts().sketch!.frame).toBeNull();
    waiting[2]!.end(new Error("`Outline` does not build, so its face is not known"));
    await settled();
    expect(parts().sketch).toMatchObject({ frame: null, apart: "“Outline” does not build, so its face is not known." });

    // The part is another one: asked again, and what is known stays until the answer.
    parts().sketchOn({ plane: "xy" });
    waiting[3]!.end();
    await settled();
    part.edit({ ops: [{ op: "rename_feature", feature: "f4", name: "Base" }], label: "Rename" });
    await parts().refresh();
    parts().reapplySketch();
    expect(planes()).toHaveLength(5);
    expect(parts().sketch).toMatchObject({ frame: { normal: [0, 0, 1] }, apart: null });
    // One that is saved has them in the part.
    parts().cancelSketch();
    parts().editSketch("f1");
    expect(store.getState().parts.sketch!.frame).toEqual(part.features[0]!.frame);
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

  describe("while something is dragged", () => {
    async function dragging() {
      const waiting: { to: P2; answer: (more?: boolean, at?: P2) => void }[] = [];
      const solver = fakeSolver();
      const all = await open({
        sketch: (p) => {
          const drag = p["drag"] as { to: P2 } | undefined;
          return drag === undefined ? solver.answer(p) : new Promise((r) => waiting.push({ to: drag.to, answer: (more = false, at = drag.to) => r({ solved: { ...solver.answer(p).solved, drag: { at, reached: !more, more } } }) }));
        },
      });
      all.parts().editSketch("f1");
      const d = new Draft(emptySketch({ plane: "xy" }));
      const p = d.point([0, 0]);
      await all.parts().draw(d.fields);
      const to = (x: number) => all.parts().drag({ of: p, from: [0, 0], to: [x, 0] });
      return { ...all, waiting, to, asked: () => waiting.map((w) => w.to[0]), now: () => all.parts().sketch!.fields!.entities[0]!.at };
    }

    it("sends one frame at a time, the last for where the pointer is by then, and tells who watches and not the state", async () => {
      const { parts, store, waiting, to, asked, now } = await dragging();
      const seen: (P2 | null)[] = [];
      parts().watchDrag((f) => seen.push(f === null ? null : (Object.values(f.solved.points)[0] as P2)));
      let changes = 0;
      const stop = store.subscribe(() => changes++);
      for (const x of [1, 2, 3]) void to(x);
      await settled();
      expect(asked()).toEqual([1]);
      waiting[0]!.answer();
      await settled();
      expect(asked()).toEqual([1, 3]);
      waiting[1]!.answer();
      await settled();
      expect(seen).toEqual([[1, 0], [3, 0]]);
      expect([changes, now()]).toEqual([0, [0, 0]]);
      stop();
      await parts().drag(null);
      expect(seen.at(-1)).toBeNull();
      expect(now()).toEqual([3, 0]);
      parts().undoDraw();
      expect(now()).toEqual([0, 0]);
    });

    it("sends a frame that did not get there again once the pointer rests or lets go, and only for as long as that helps", async () => {
      const { parts, waiting, to, asked } = await dragging();
      void to(9);
      await settled();
      waiting[0]!.answer(true, [1, 0]);
      await settled();
      // It may only be between two moves.
      expect(asked()).toEqual([9]);
      void to(10);
      await settled();
      expect(asked()).toEqual([9, 10]);
      waiting[1]!.answer(true, [2, 0]);
      await settled(150);
      expect(asked()).toEqual([9, 10, 10]);
      waiting[2]!.answer(true, [5, 0]);
      await settled();
      // The same place once more is no move.
      void to(10);
      await settled();
      expect(asked()).toHaveLength(3);
      const done = parts().drag(null);
      await settled();
      expect(asked()).toEqual([9, 10, 10, 10]);
      waiting[3]!.answer(true, [5, 0]);
      await done;
      expect(asked()).toHaveLength(4);
    });

    it("sends the name of the drawing and where the pointer is, and the whole of it once more where the session has it no longer; what a frame does not say stays as it was", async () => {
      const { parts, solver, solves } = await open();
      parts().editSketch("f1");
      const d = new Draft(emptySketch({ plane: "xy" }));
      const [a, b] = [d.point([0, 0]), d.point([9, 0])];
      d.constrain("fix", b);
      await parts().draw(d.fields);
      const frames = () => solves().filter((s) => s.params["drag"] !== undefined).map((s) => Object.keys(s.params).filter((k) => k !== "projectId").toSorted().join());
      const drag = async (x: number) => {
        await parts().drag({ of: a, from: [0, 0], to: [x, 0] });
      };
      const said = parts().sketch!;
      await drag(1);
      await drag(2);
      expect(frames()).toEqual(["drag,drawing,part", "drag,drawing,part"]);
      expect(parts().sketch).toMatchObject({ solved: { free: said.solved!.free, rules: said.solved!.rules }, frame: said.frame });
      solver.drawings.clear();
      await drag(3);
      await drag(4);
      expect(frames().slice(2)).toEqual(["drag,drawing,part", "drag,feature,part,sketch", "drag,drawing,part"]);
      await parts().drag(null);
      expect(parts().sketch!.fields!.entities[0]!.at).toEqual([4, 0]);
      // What a tool made has no name yet.
      const made = parts().sketch!.fields!;
      const plain = solver.answer;
      solver.answer = (p) => (p["tool"] === undefined ? plain(p) : ({ part: "plate", feature: "f1", change: { sketch: made }, solved: solver.solve(made as never) } as never));
      await parts().applyTool({ do: "trim", of: a, at: [0, 0] });
      await parts().drag({ of: a, from: [4, 0], to: [5, 0] });
      expect(frames().at(-1)).toBe("drag,feature,part,sketch");
      // Overtaken by a newer one, it is dropped and not sent again.
      const n = frames().length;
      solver.answer = () => {
        throw new RpcCallError("conflict", "a newer frame came");
      };
      await parts().drag({ of: a, from: [4, 0], to: [6, 0] });
      expect(frames()).toHaveLength(n + 1);
    });

    it("lets go of it when the sketch is closed or is out of date, so the next drag is another", async () => {
      const { parts, waiting, to, asked, now } = await dragging();
      const seen: unknown[] = [];
      parts().watchDrag((f) => seen.push(f));
      void to(1);
      await settled();
      parts().cancelSketch();
      expect(seen).toEqual([null]);
      waiting[0]!.answer();
      await settled();
      expect(seen).toEqual([null]);
      parts().restoreSketch();
      await settled();
      void to(5);
      await settled();
      expect(asked()).toEqual([1, 5]);
      waiting[1]!.answer();
      await parts().drag(null);
      expect(now()).toEqual([5, 0]);
    });
  });

  it("asks about a sketch the part does not have as it asks about one it has, the first of an empty part too, with the place it would get", async () => {
    const { parts, solves, edits } = await open({ bare: true });
    parts().newSketch({ plane: "xy" });
    await parts().draw(withLine(parts().sketch!.fields!, [0, 0], [5, 0]));
    const { fields, solved } = parts().sketch!;
    expect(solves().at(-1)!.params).toMatchObject({ part: "plate", sketch: { on: { plane: "xy" } } });
    expect(Object.keys(solves().at(-1)!.params).toSorted()).toEqual(["part", "projectId", "sketch"]);
    expect(solved).toMatchObject({ status: "under", freedom: 4, free: fields!.entities.map((e) => e.id) });
    // It is solved while it is dragged, as any other is.
    const end = fields!.entities[1]!.id;
    void parts().drag({ of: end, from: [5, 0], to: [8, 3] });
    await parts().drag(null);
    expect(solves().filter((s) => s.params["drag"] !== undefined)).not.toEqual([]);
    expect(parts().sketch!.fields!.entities[1]!.at).toEqual([8, 3]);
    expect(edits()).toEqual([]);
  });

  it("says where a new sketch would go when the list is rolled back, and nothing of a place for one that is saved", async () => {
    const { parts, solves } = await open();
    parts().rollTo("f1");
    parts().newSketch({ plane: "xy" });
    await parts().draw(withLine(parts().sketch!.fields!, [0, 0], [5, 0]));
    expect(solves().at(-1)!.params).toMatchObject({ after: "f1" });
    expect(solves().at(-1)!.params).not.toHaveProperty("feature");
    parts().cancelSketch();
    parts().editSketch("f1");
    await settled();
    expect(solves().at(-1)!.params).toMatchObject({ feature: "f1" });
    expect(solves().at(-1)!.params).not.toHaveProperty("after");
  });

  it("a tool's answer is the drawing, as one change; one that cannot says why and changes nothing", async () => {
    let answer: (p: Record<string, unknown>) => unknown = () => {
      throw new Error("`Outline`: the lines do not meet");
    };
    const solver = fakeSolver();
    const { parts, edits, solves } = await open({ sketch: (p) => (p["tool"] === undefined ? solver.answer(p) : answer(p)) });
    parts().editSketch("f1");
    await settled();
    const was = parts().sketch!.fields;
    expect(await parts().applyTool({ do: "fillet", of: ["l1", "l2"], radius: "2 mm" })).toBe(false);
    expect(parts().sketch!.error!.text).toBe("“Outline”: the lines do not meet.");
    expect(parts().sketch).toMatchObject({ fields: was, working: false });
    const made = withLine(emptySketch({ plane: "xy" }), [0, 0], [4, 4]);
    answer = () => ({ change: { sketch: { kind: "sketch", ...made }, notes: ["The size went with the corner."] }, solved: { status: "under", freedom: 4, points: {} } });
    expect(await parts().applyTool({ do: "trim", of: "c3", at: [1, 1] })).toBe(true);
    expect(parts().sketch).toMatchObject({ fields: { entities: made.entities }, solved: { freedom: 4 }, notes: ["The size went with the corner."], error: null });
    // The drawing goes along, so nothing had to be saved before it, and the part is not worked out again.
    expect(JSON.stringify(edits())).not.toContain("sketch_tool");
    expect(solves().at(-1)!.params).toMatchObject({ feature: "f1", sketch: { entities: was!.entities }, tool: { do: "trim" } });
    parts().undoDraw();
    expect(parts().sketch!.fields!.entities).toEqual(was!.entities);
    // It is on the plane it was on, also where the answer says what was left out before: the drawing stays in view.
    const places = () => solves().filter((s) => s.params["place"] === true).length;
    const [before, { frame }] = [places(), parts().sketch!];
    expect(frame).not.toBeNull();
    answer = () => ({ change: { sketch: { ...made, origin: "part", flip: false, turn: "0 deg" } }, solved: { status: "under", freedom: 4, points: {} } });
    void parts().applyTool({ do: "trim", of: "c3", at: [1, 1] });
    await settled();
    await parts().draw(withLine(parts().sketch!.fields!, [0, 0], [5, 0]));
    expect([places(), parts().sketch!.frame]).toEqual([before, frame]);
    // The same on one that is nowhere yet.
    parts().cancelSketch();
    parts().newSketch({ plane: "xy" });
    await parts().draw(withLine(parts().sketch!.fields!, [0, 0], [5, 0]));
    expect(await parts().applyTool({ do: "trim", of: "c3", at: [1, 1] })).toBe(true);
    expect(solves().at(-1)!.params).not.toHaveProperty("feature");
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

  it("stays, to be made again, when another program saved the part's file in the same moment", async () => {
    const { parts, part } = await open({
      edit: () => {
        part.edit({ ops: [{ op: "rename_feature", feature: "f4", name: "Base" }], label: "Rename" });
        return { applied: false, summary: "", model_hash: "h2" };
      },
    });
    parts().newSketch({ plane: "xy" });
    await parts().draw(withLine(parts().sketch!.fields!, [0, 0], [5, 0]));
    const drawn = parts().sketch!.fields;
    expect(await parts().confirmSketch()).toBe(false);
    expect(parts().problem).toMatchObject({ title: "Sketch 1 was not saved", messages: [expect.stringContaining("Another program saved")] });
    expect(parts().sketch).toMatchObject({ stale: true, fields: drawn });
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

  describe("while it is written, or asked about, and something else happens", () => {
    /** Edits wait until they are let through. */
    async function slow(over: { sketch?: (p: Record<string, unknown>) => unknown } = {}) {
      const waiting: (() => void)[] = [];
      let hold = true;
      const all = await open({
        ...over,
        edit: (p) => {
          const write = () => ({ ...(all.part.edit(p) as object), revision: all.part.doc().revision });
          return hold ? new Promise((r) => waiting.push(() => r(write()))) : write();
        },
      });
      const through = async () => {
        hold = false;
        for (const go of waiting.splice(0)) go();
        await settled(20);
      };
      return { ...all, through };
    }
    const sketches = (part: Awaited<ReturnType<typeof open>>["part"]) => part.features.filter((f) => f.kind === "sketch").map((f) => f.name);
    const ids = (f: SketchFields | null | undefined) => f?.entities.map((e) => e.id);
    const change = (part: Awaited<ReturnType<typeof open>>["part"], op: Record<string, unknown>) => part.edit({ ops: [op], label: "Theirs" });

    it("takes a move that is still held along when it is confirmed, and the next sketch has nothing of it", async () => {
      const { parts, part } = await open();
      parts().newSketch({ plane: "xy" });
      await parts().draw(withLine(parts().sketch!.fields!, [0, 0], [5, 0]));
      const end = parts().sketch!.fields!.entities[1]!.id;
      void parts().drag({ of: end, from: [5, 0], to: [8, 3] });
      expect(await parts().confirmSketch()).toBe(true);
      const saved = part.features.at(-1)!.fields as unknown as SketchFields;
      expect(saved.entities[1]!.at).toEqual([8, 3]);

      parts().newSketch({ plane: "xz" });
      await parts().draw(withLine(parts().sketch!.fields!, [0, 0], [1, 0]));
      await parts().draw(withLine(parts().sketch!.fields!, [0, 9], [1, 9]));
      const was = ids(parts().sketch!.fields);
      void parts().drag({ of: parts().sketch!.fields!.entities[0]!.id, from: [0, 0], to: [0, 2] });
      await parts().drag(null);
      expect(parts().sketch!.fields!.on).toEqual({ plane: "xz" });
      expect(ids(parts().sketch!.fields)).toEqual(was);
      expect(parts().sketch!.fields!.entities[0]!.at).toEqual([0, 2]);
    });

    it("goes on with a drag on the sketch as somebody else has changed it, and keeps what they drew", async () => {
      const { parts, part } = await open();
      parts().editSketch("f1");
      await settled();
      const fields = parts().sketch!.fields!;
      const of = fields.entities[0]!.id;
      void parts().drag({ of, from: [0, 0], to: [1, 1] });
      await settled();
      change(part, { op: "change_feature", feature: "f1", set: { entities: [...fields.entities, { id: "p900", type: "point", at: [7, 7] }] } });
      await parts().refresh();
      expect(ids(parts().sketch!.fields)).toContain("p900");
      void parts().drag({ of, from: [0, 0], to: [2, 2] });
      await parts().drag(null);
      expect(ids(parts().sketch!.fields)).toContain("p900");
      expect(parts().sketch!.fields!.entities[0]!.at).toEqual([2, 2]);
      await parts().confirmSketch();
      expect(ids(part.features[0]!.fields as unknown as SketchFields)).toContain("p900");
    });

    it("lets go of a tool whose answer comes for the sketch as it was before somebody changed the part, and says so", async () => {
      const solver = fakeSolver();
      const tools: ((v: unknown) => void)[] = [];
      const { parts, part } = await open({ sketch: (p) => (p["tool"] === undefined ? solver.answer(p) : new Promise((r) => tools.push(r))) });
      parts().editSketch("f1");
      await settled();
      const done = parts().applyTool({ do: "trim", of: "c3", at: [1, 1] });
      change(part, { op: "rename_feature", feature: "f4", name: "Base" });
      await parts().refresh();
      tools[0]!({ change: { sketch: emptySketch({ plane: "xy" }) }, solved: { status: "full", freedom: 0, points: {} } });
      expect(await done).toBe(false);
      expect(parts().sketch).toMatchObject({ working: false, error: { text: expect.stringContaining("The part changed") as unknown } });
      const was = parts().sketch!.fields!;
      await parts().draw(withLine(was, [50, 0], [55, 0]));
      expect(parts().sketch!.fields!.entities).toHaveLength(was.entities.length + 3);
      expect(await parts().confirmSketch()).toBe(true);
    });

    it("is not cancelled and takes no change while it is written", async () => {
      const { parts, part, through } = await slow();
      parts().newSketch({ plane: "xy" });
      const one = withLine(parts().sketch!.fields!, [0, 0], [5, 0]);
      await parts().draw(one);
      const written = parts().confirmSketch();
      await settled();
      expect(parts().sketch!.saving).toBe(true);
      parts().cancelSketch();
      await parts().draw(withLine(parts().sketch!.fields!, [0, 9], [5, 9]));
      parts().sketchOn({ plane: "xz" });
      expect(parts().undoDraw()).toBe(false);
      expect(await parts().applyTool({ do: "trim", of: "l3", at: [1, 0] })).toBe(false);
      void parts().drag({ of: "p1", from: [0, 0], to: [1, 1] });
      await parts().drag(null);
      expect(ids(parts().sketch!.fields)).toEqual(ids(one));
      await through();
      expect(await written).toBe(true);
      expect(parts()).toMatchObject({ sketch: null, cancelled: null });
      expect(sketches(part)).toEqual(["Outline", "Sketch 1"]);
      expect(ids(part.features.at(-1)!.fields as unknown as SketchFields)).toEqual(ids(one));
    });

    it("is not brought back a second time when it was left for another part while it was written", async () => {
      const { parts, part, through } = await slow();
      const draw = async () => {
        parts().newSketch({ plane: "xy" });
        await parts().draw(withLine(parts().sketch!.fields!, [0, 0], [5, 0]));
      };
      await draw();
      void parts().confirmSketch();
      await settled();
      parts().show("sled");
      await through();
      parts().show("plate");
      await settled(20);
      expect(sketches(part)).toEqual(["Outline", "Sketch 1"]);
      expect(parts().sketch).toBeNull();
      expect(parts().busy).toBe(false);
    });
  });
});
