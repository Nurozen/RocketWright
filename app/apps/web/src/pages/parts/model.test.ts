import { describe, expect, it } from "vitest";
import { entry, plate } from "./fixtures.ts";
import { bodyCount, kindIcon, kindLabel, matchingFeatures, nameProblem, newPartName, paramHint, partIdFor, stateNote } from "./model.ts";

describe("a new part", () => {
  it("gets a file id from its name: letters, digits and underscores, opening with a letter, and free", () => {
    expect(partIdFor("Avionics sled", [])).toBe("avionics_sled");
    expect(partIdFor("  Été — №3 ", [])).toBe("ete_no3");
    expect(partIdFor("38 mm carrier", [])).toBe("part_38_mm_carrier");
    expect(partIdFor("翼", [])).toBe("part");
    expect(partIdFor("Sled", ["sled", "sled_2"])).toBe("sled_3");
    expect(partIdFor("x".repeat(80), [])).toHaveLength(48);
  });
  it("is offered a name no part has", () => {
    expect(newPartName([])).toBe("Part 1");
    expect(newPartName(["part 1", "Sled", "Part 2 "])).toBe("Part 3");
    expect([nameProblem("  "), nameProblem("Lid")]).toEqual(["Give the part a name.", null]);
  });
});

describe("words", () => {
  it("names every kind, one it does not know included", () => {
    expect([kindLabel("linear_pattern"), kindLabel("draft_angle")]).toEqual(["Linear pattern", "Draft angle"]);
    expect([kindIcon("hole"), kindIcon("draft_angle")]).toEqual(["hole", "part"]);
    expect([bodyCount(1), bodyCount(0), bodyCount(4)]).toEqual(["1 body", "0 bodies", "4 bodies"]);
  });
  it("says where a part stands only when there is something to say", () => {
    expect(stateNote(entry("a"))).toBeNull();
    expect(stateNote(entry("a", { state: "building" }))).toBeNull();
    expect(stateNote(entry("a", { state: "failed", state_message: "The worker stopped twice." }))).toEqual({ tone: "danger", text: "This part could not be built. The worker stopped twice." });
    expect(stateNote(entry("a", { state: "differs" }))?.tone).toBe("warning");
    for (const state of ["cyclic", "unreadable"] as const) expect(stateNote(entry("a", { state }))?.tone).toBe("danger");
  });
  it("tells an expression's value, and a plain value's meaning", () => {
    const [width, half] = plate().params;
    expect(paramHint(width!)).toBe("Across the plate");
    expect(paramHint(half!)).toBe("Comes to 20 mm.");
    expect(paramHint({ ...half!, resolved: null })).toBeUndefined();
  });
});

it("filters features by name or by kind", () => {
  const names = (q: string) => matchingFeatures(plate().features, q).map((f) => f.name);
  expect(names(" SLAB")).toEqual(["Slab"]);
  expect(names("fillet")).toEqual(["Rounded edge"]);
  expect(names("")).toHaveLength(3);
  expect(names("zzz")).toEqual([]);
});
