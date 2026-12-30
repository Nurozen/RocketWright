import { describe, expect, it } from "vitest";
import { plate } from "./fixtures.ts";
import { refOptions, refWords, type RefContext } from "./refWords.ts";

const doc = plate({ features: [...plate().features, { id: "f8", name: "Mid plane", kind: "plane", status: "ok", fields: {} }] });
const ctx: RefContext = {
  doc,
  above: doc.features,
  bodies: ["f4"],
  components: [{ id: "bay", name: "Payload bay" }],
  parts: [{ id: "plate", name: "Plate" }, { id: "sled", name: "Sled" }],
  naming: { of: (_, name) => (name === "Slab/z1" ? "Slab · top face" : null) },
};

describe("a reference in words", () => {
  it.each([
    [{ plane: "xy" }, "Top plane, XY"],
    [{ plane: "f8" }, "Mid plane"],
    [{ plane: "f99" }, "A plane that was deleted"],
    [{ axis: "z" }, "Z axis"],
    [{ point: "origin" }, "Origin"],
    [{ feature: "f5" }, "Rounded edge"],
    [{ component: "bay" }, "Payload bay"],
    [{ part: "sled" }, "Sled"],
    [{ sketch_point: "f1/p2" }, "Outline · centre of circle 1"],
    [{ sketch_curve: "f1/c3" }, "Outline · circle 1"],
    [{ face: "Slab/z1" }, "Slab · top face"],
    [{ face: "Slab/z1", label: "where the board sits" }, "where the board sits"],
    // The session's own label is written for a program.
    [{ face: "Slab/z1", label: 'flat face of "Slab" from `l80`, facing +Z' }, "Slab · top face"],
    [{ edge: "f4:gone" }, "An edge"],
  ])("%j", (ref, words) => {
    expect(refWords(ref as never, ctx)).toBe(words);
  });
});

describe("what is chosen by name", () => {
  const labels = (takes: string[], many = false) => refOptions(takes, many, ctx).map((o) => o.label);
  it("offers what the canvas does not show, of the kinds the field takes", () => {
    expect(labels(["plane", "face", "frame"])).toEqual(["Top plane, XY", "Front plane, XZ", "Right plane, YZ", "Mid plane"]);
    expect(labels(["feature"])).toEqual(["Slab", "Rounded edge"]);
    expect(labels(["part"])).toEqual(["Sled"]);
    expect(labels(["edge"])).toEqual([]);
  });

  it("offers all the points of a sketch at once where the field takes many", () => {
    const entities = ["a", "b", "c"].map((id) => ({ id, type: "point" }));
    const sketch = { ...ctx, above: [{ id: "f2", name: "Holes", kind: "sketch", status: "ok" as const, fields: { entities } }], doc: plate({ features: [{ id: "f2", name: "Holes", kind: "sketch", status: "ok", fields: { entities } }] }) };
    const options = refOptions(["sketch_point"], true, sketch);
    expect(options.map((o) => o.label)).toEqual(["Holes · all 3 points", "Holes · point 1", "Holes · point 2", "Holes · point 3"]);
    expect(options[0]!.refs).toHaveLength(3);
    expect(refOptions(["sketch_point"], false, sketch)).toHaveLength(3);
  });
});
