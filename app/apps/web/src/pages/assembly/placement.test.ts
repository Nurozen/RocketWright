/** What the Placement panel reads and writes, each edit put through the real model. */
import type { EvaluatedModel, PatchOp, schema } from "@rw/contracts";
import { beforeAll, describe, expect, it } from "vitest";
import { componentDoc } from "../components/source.ts";
import { componentIdFor, documentWords, firstPlacement, followers, mateChoices, mateWords, newPartOps, ownFrames, placementOps, readPlacement, sourceOf, type Component, type Placement } from "./placement.ts";
import { copyMatrices } from "../../viewport/placed-parts.ts";
import type { EvalComponent, PartBox } from "../../viewport/part-shapes.ts";
import { litCore, litFiles, written, type Files } from "./placementFixture.ts";

let core: Awaited<ReturnType<typeof litCore>>;
const lit = litFiles();
const read = (files: Files, ops: PatchOp[] = []): EvaluatedModel => core.applyAndEval({ files, ops });
const find = (m: EvaluatedModel, id: string) => m.components.find((c) => c.id === id)! as Component;
const placed = (m: EvaluatedModel, id: string) => find(m, id).shape as schema.PlacedPart;

beforeAll(async () => {
  core = await litCore();
});

/** Writes `change` on `id`, checks that it is read back as it was asked for, and gives the files and the model. */
function place(files: Files, id: string, change: Partial<Placement>) {
  const before = read(files);
  const c = find(before, id);
  const want: Placement = { ...readPlacement(files, c, before.components)!, ...change };
  const ops = placementOps(files, before.components, c, want);
  const after = written(files, ops);
  const model = read(after);
  expect(readPlacement(after, find(model, id), model.components)).toEqual(want);
  expect(placementOps(after, model.components, find(model, id), want)).toEqual([]);
  return { ops, files: after, model, doc: componentDoc(after, id)! };
}

describe("a placement that is read", () => {
  it("is the attachment where there is no mount, and the mount where there is one", () => {
    const m = read(lit);
    expect(readPlacement(lit, find(m, "carrier"), m.components)).toEqual({ frame: "mid", on: { component: "payload_tube", frame: "mid" }, x: "", y: "", z: "", spin: "", turn: "", flip: false });
    expect(readPlacement(lit, find(m, "light_strip"), m.components)).toMatchObject({ frame: "mid", on: { component: "carrier", frame: "f45" } });
    expect(readPlacement(lit, find(m, "nose"), m.components)).toBeNull();
  });

  it("keeps an expression as it was written, and adds up what a mount without a target starts from", () => {
    const files = written(lit, [
      { op: "add", path: "/c/carrier/attach", value: { to: "payload_tube.mid", at: "mid", offset: "= payload_tube.length / 10", spin: "15 deg" } as never },
      { op: "add", path: "/c/carrier/mount", value: { offset: { x: "2 mm", z: "1 mm" } } as never },
    ]);
    expect(readPlacement(files, find(read(files), "carrier"), read(files).components)).toMatchObject({ frame: "mid", on: { component: "payload_tube", frame: "mid" }, x: "= payload_tube.length / 10 + (2 mm)", z: "1 mm", spin: "15 deg" });
  });
});

describe("a placement that is written", () => {
  it("is the short form while it can be, and moves the part by as much", () => {
    const { ops, doc, model } = place(lit, "carrier", { x: "6 mm" });
    expect(doc["attach"]).toEqual({ to: "payload_tube.mid", at: "mid", offset: "6 mm" });
    expect(ops).toHaveLength(1);
    expect(find(model, "carrier").x_fore - find(read(lit), "carrier").x_fore).toBeCloseTo(0.006, 9);
  });

  it("is a mount off the axis, on a wall or on another part, and the model takes each", () => {
    for (const change of [{ y: "2 mm" }, { on: { component: "payload_tube", frame: "bore" }, frame: "f45" }, { on: { component: "sled", frame: "fore" } }, { flip: true }, { turn: "90 deg" }] satisfies Partial<Placement>[]) {
      const { doc, model } = place(lit, "carrier", change);
      expect(doc["mount"], JSON.stringify(change)).toBeDefined();
      expect(placed(model, "carrier").mount!.status, JSON.stringify(change)).toBe("current");
    }
  });

  it("belongs to the surface when it is on the outside of a body, and to what holds the other part when it is on one", () => {
    expect(place(lit, "sled", { on: { component: "airframe", frame: "outer" } }).doc["attach"]).toEqual({ to: "airframe.outer" });
    expect(place(lit, "sled", { on: { component: "carrier", frame: "fore" } }).doc["attach"]).toEqual({ to: "payload_tube.mid" });
    // Neither a bulkhead nor the coupler it is in holds a part: the bay around them does.
    expect(place(lit, "carrier", { on: { component: "bay_bulkhead", frame: "axis" } }).doc["attach"]).toMatchObject({ to: expect.stringMatching(/^electronics_bay\./) });
  });

  it("drops the mount again when the part goes back onto the axis", () => {
    const off = place(lit, "carrier", { y: "2 mm" });
    const back = place(off.files, "carrier", { y: "" });
    expect(back.ops).toContainEqual({ op: "remove", path: "/c/carrier/mount" });
    expect(back.doc["mount"]).toBeUndefined();
    expect(back.doc["attach"]).toEqual({ to: "payload_tube.mid", at: "mid" });
  });

  it("is nothing where nothing changed, whatever a zero is written as", () => {
    const m = read(lit);
    const c = find(m, "carrier");
    expect(placementOps(lit, m.components, c, { ...readPlacement(lit, c, m.components)!, x: "0 mm", spin: "0 deg" })).toEqual([]);
  });

  it("keeps what it is attached to while it stays on the face it is on, and takes another with another", () => {
    const target = { component: "carrier", face: "f1:face.x", label: "a rail" };
    const files = written(lit, [{ op: "add", path: "/c/light_strip/mount", value: { frame: "mid", on: target } as never }]);
    const m = read(files);
    const c = find(m, "light_strip");
    const now = readPlacement(files, c, m.components)!;
    expect(now.on).toEqual({ component: "carrier", frame: "f1:face.x", face: "a rail" });
    const ops = placementOps(files, m.components, c, { ...now, x: "3 mm" });
    expect(ops.at(-1)).toEqual({ op: "add", path: "/c/light_strip/mount", value: { frame: "mid", on: target, offset: { x: "3 mm" } } });
    expect(ops[0]).toMatchObject({ path: "/c/light_strip/attach", value: { to: "payload_tube.mid" } });
  });

  it("is on a face of a component by its lasting name, and belongs inside or outside as the face is", () => {
    const on = (component: string, frame: string) => ({ component, frame, face: "flat face" });
    const inside = place(lit, "carrier", { on: on("nose", "aft bore"), x: "2 mm" });
    expect(inside.doc["mount"]).toEqual({ frame: "mid", on: { component: "nose", face: "aft bore", label: "flat face" }, offset: { x: "2 mm" } });
    expect(inside.doc["attach"]).toMatchObject({ to: expect.stringMatching(/^nose\./) });
    // Where that is has to be measured, which the preview core cannot.
    expect(placed(inside.model, "carrier").mount!.status).toBe("pending");
    for (const c of ["fins", "button_fore"]) expect(place(lit, "sled", { on: on(c, c === "fins" ? "flat_a.2" : "aft") }).doc["attach"]).toEqual({ to: "airframe.outer" });
    const again = place(inside.files, "carrier", { on: { component: "payload_tube", frame: "mid" }, x: "" });
    expect(again.doc["mount"]).toBeUndefined();
  });
});

describe("a part that is only attached", () => {
  /** Where the part lies, in the rocket's axes: the matrix the view draws it by. */
  const lies = (m: EvaluatedModel, id: string) => {
    const c = find(m, id) as EvalComponent;
    const shape = placed(m, id);
    return copyMatrices(c, shape, shape.solid as PartBox)[0]!.toArray();
  };
  const attached = (attach: Record<string, unknown>) => written(lit, [{ op: "add", path: "/c/sled/attach", value: attach as never }, { op: "remove", path: "/c/sled/mount" }]);
  const WAYS = [
    { to: "airframe.outer", at: "mid" },
    { to: "airframe.outer", at: "fore", offset: "= c.airframe.length / 4", spin: "30 deg" },
    { to: "airframe.inner", at: "fore", offset: "40 mm" },
    { to: "airframe.mid", at: "mid", radial: "7 mm", spin: "-45 deg" },
    { to: "airframe.mid", at: "mid", radial: "outer" },
    { to: "nose.base", at: "aft" },
    { to: "nose.tip", at: "fore", offset: "90 mm" },
    { to: "nose.shoulder_aft", at: "aft" },
  ];

  it.each(WAYS)("stays where it is when a turn of nearly nothing makes a mount of %o", (attach) => {
    const files = attached(attach);
    const before = read(files);
    const { model, doc } = place(files, "sled", { turn: "0.000001 deg" });
    expect(model.diagnostics.filter((d) => d.severity === "error")).toEqual([]);
    expect(placed(model, "sled").mount!.status).toBe("current");
    const was = lies(before, "sled");
    lies(model, "sled").forEach((v, i) => expect(v, `element ${i}`).toBeCloseTo(was[i]!, 6));
    // It is still inside or outside of what it was.
    expect((doc["attach"] as Record<string, unknown>)["to"]).toBe(attach.to);
  });

  it.each(WAYS)("keeps the words it was attached in when it is only moved along or turned about the rocket: %o", (attach) => {
    const files = attached(attach);
    expect(place(files, "sled", { spin: "10 deg" }).doc["attach"]).toEqual({ ...attach, spin: "10 deg" });
    const { doc, model } = place(files, "sled", { x: "12 mm" });
    expect(doc["mount"]).toBeUndefined();
    const [was, now] = [lies(read(files), "sled"), lies(model, "sled")];
    for (const i of [13, 14]) expect(now[i]).toBeCloseTo(was[i]!, 9);
  });

  it("can be taken off the outside, and back onto it, from what the panel shows", () => {
    const files = attached({ to: "airframe.outer", at: "mid" });
    const m = read(files);
    expect(readPlacement(files, find(m, "sled"), m.components)).toMatchObject({ on: { component: "airframe", frame: "fore" }, y: "= c.airframe.od / 2" });
    const inside = place(files, "sled", { y: "" });
    expect(inside.doc["attach"]).toEqual({ to: "airframe.fore", at: "mid" });
    const wall = place(files, "sled", { on: { component: "airframe", frame: "outer" }, y: "" });
    expect(wall.doc).toMatchObject({ attach: { to: "airframe.outer" }, mount: { on: "airframe.outer" } });
    // A mount that is moved again stays outside as well.
    const higher = place(files, "sled", { y: "40 mm" });
    expect(place(higher.files, "sled", { y: "41 mm" }).doc["attach"]).toEqual({ to: "airframe.outer" });
  });
});

describe("a part that is not in the rocket", () => {
  it("starts in the middle of the tube that is selected, or of the last one", () => {
    const { components } = read(lit);
    expect(firstPlacement(components as Component[], ["payload_tube"])).toMatchObject({ frame: "mid", on: { component: "payload_tube", frame: "mid" } });
    expect(firstPlacement(components as Component[], [])!.on.component).not.toBe("payload_tube");
    expect(firstPlacement([], [])).toBeNull();
  });

  it("gets an id of its own and its place in one edit", () => {
    const m = read(lit);
    const all = m.components as Component[];
    expect(componentIdFor(all, "led")).toBe("led");
    expect(componentIdFor(all, "carrier")).not.toBe("carrier");
    const ops = newPartOps(all, "led", "led", "petg", { ...firstPlacement(all, ["payload_tube"])!, on: { component: "carrier", frame: "f45" }, frame: "aft" });
    const now = read(lit, ops);
    expect(ops).toHaveLength(1);
    expect(placed(now, "led").mount!.status).toBe("current");
    expect(find(now, "led").material).toBe("petg");
  });
});

describe("what there is to choose", () => {
  it("leaves out the part and what is placed on it, and says each in words", () => {
    const all = read(lit).components as Component[];
    const skip = followers(all, "carrier");
    expect([...skip].sort()).toEqual(["carrier", "light_strip"]);
    const choices = mateChoices(all, skip);
    expect(choices.map((c) => c.component.id)).toEqual(expect.arrayContaining(["payload_tube", "sled", "nose"]));
    expect(choices.map((c) => c.component.id)).not.toContain("light_strip");
    expect(mateWords(lit, all, { component: "payload_tube", frame: "aft" })).toEqual({ part: "Clear payload tube", frame: "aft end" });
    expect(mateWords(lit, all, { component: "nose", frame: "aft" })).toEqual({ part: "Nosecone", frame: "base" });
    expect(mateWords(lit, all, { component: "nose", frame: "aft", face: "flat face, the aft, facing +X" })).toEqual({ part: "Nosecone", frame: "aft face" });
    expect(mateWords(lit, all, { component: "fins", frame: "flat_a.2", face: "flat face" }).frame).toBe("side A of copy 2");
    expect(mateWords(lit, all, { component: "carrier", frame: "f45" }).frame).toBe(documentWords(lit, "carrier").frames.get("f45"));
    expect(ownFrames(lit, "carrier").map((f) => f.id)).toEqual(["fore", "mid", "aft", "f45"]);
  });
});

describe("what is typed into a field", () => {
  it("is in the unit shown, in its own, or an expression", () => {
    expect(sourceOf("6", "mm")).toBe("6 mm");
    expect(sourceOf(" 0.25 in ", "mm")).toBe("0.25 in");
    expect(sourceOf("45°", "deg")).toBe("45 deg");
    expect(sourceOf("payload_tube.length / 2", "mm")).toBe("= payload_tube.length / 2");
    expect(sourceOf("= 2 mm", "mm")).toBe("= 2 mm");
    expect(sourceOf("", "mm")).toBe("");
  });
});
