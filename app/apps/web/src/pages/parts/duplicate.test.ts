import { describe, expect, it } from "vitest";
import { copyName, duplicateOps, idNumber, sameIds } from "./duplicate.ts";
import { plate } from "./fixtures.ts";

const ops = (part: Parameters<typeof duplicateOps>[0]) => {
  const out = duplicateOps(part, "Copy");
  if (!out.ok) throw new Error(out.reason);
  return out.ops;
};

describe("duplicateOps", () => {
  it("makes the part again in the order of its ids, all of it", () => {
    expect(ops({ ...plate(), description: "A lid" })).toEqual([
      { op: "create_part", name: "Copy", description: "A lid" },
      { op: "set_param", name: "width", value: "40 mm", kind: "length", add: true, description: "Across the plate" },
      { op: "set_param", name: "half", value: "= params.width / 2", kind: "length", add: true },
      { op: "add_feature", name: "Outline", feature: { kind: "sketch", on: { plane: "xy" } } },
      { op: "edit_sketch", feature: "f1", entities: [{ id: "p2", type: "point", at: [0, 0] }] },
      { op: "edit_sketch", feature: "f1", entities: [{ id: "c3", type: "circle", center: "p2", radius: 20 }] },
      { op: "add_feature", name: "Slab", feature: { kind: "extrude", profiles: { sketch: "f1", pick: "material" }, distance: "4 mm" } },
      { op: "add_feature", name: "Rounded edge", feature: { kind: "fillet", edges: [{ edge: "Slab/ex01" }], radius: "1 mm" } },
    ]);
  });

  it("spends the ids the original no longer uses", () => {
    const part = plate();
    const [outline, , round] = part.features;
    // f4 was deleted: 4 is spent, so the fillet is still f5.
    expect(ops({ ...part, params: [], features: [outline!, round!] }).slice(-3)).toEqual([
      { op: "add_feature", name: "Unused", feature: { kind: "sketch", on: { plane: "xy" }, entities: [] } },
      { op: "delete_feature", feature: "f4" },
      { op: "add_feature", name: "Rounded edge", feature: { kind: "fillet", edges: [{ edge: "Slab/ex01" }], radius: "1 mm" } },
    ]);
    // Three in a row take one sketch with two points.
    const later = { ...round!, id: "f7" };
    const spent = ops({ ...part, params: [], features: [outline!, later] }).find((o) => o["name"] === "Unused") as { feature: { entities: unknown[] } };
    expect(spent.feature.entities).toHaveLength(2);
  });

  it("puts back the order, the features that are switched off, and the looks", () => {
    const part = plate();
    const [outline, slab, round] = part.features;
    const look = { on: [{ body: "f4" }], color: "#aabbcc", roughness: 0.4 };
    const last = ops({ ...part, features: [outline!, round!, { ...slab!, status: "suppressed" }], appearances: [look] }).slice(-3);
    expect(last).toEqual([
      { op: "move_feature", feature: "f5", after: "f1" },
      { op: "set_appearance", on: [{ body: "f4" }], look: { color: "#aabbcc", roughness: 0.4 } },
      { op: "suppress_feature", feature: "f4" },
    ]);
  });

  it("says why a part with ids of another form cannot be copied", () => {
    const part = plate();
    expect(duplicateOps({ ...part, features: [{ ...part.features[1]!, id: "slab" }] }, "Copy")).toEqual({ ok: false, reason: 'its feature "Slab" has the id slab, which a copy cannot be given' });
  });
});

describe("sameIds", () => {
  const ids = { Outline: "f1", "f1/p2": "p2", "f1/c3": "c3", Slab: "f4", "Rounded edge": "f5" };
  it("wants every item under its own id and no feature the original does not have", () => {
    expect(sameIds(plate(), ids)).toBe(true);
    expect(sameIds(plate(), { ...ids, Unused: "f9" })).toBe(true);
    expect(sameIds(plate(), { ...ids, "f1/c3": "c4" })).toBe(false);
    expect(sameIds(plate(), { ...ids, Slab: "f6" })).toBe(false);
    expect(sameIds(plate(), {})).toBe(false);
  });
});

it("numbers ids and copies", () => {
  expect([idNumber("f18"), idNumber("pt7"), idNumber("f0"), idNumber("slab"), idNumber("9")]).toEqual([18, 7, null, null, null]);
  expect(copyName("Sled", ["Sled"])).toBe("Sled copy");
  expect(copyName("Sled", ["Sled", "SLED COPY", "Sled copy 2"])).toBe("Sled copy 3");
});
