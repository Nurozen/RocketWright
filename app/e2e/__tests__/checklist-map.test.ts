import { describe, expect, it } from "vitest";
import { checklistItems, checklistMapProblems, itemsOf, loadChecklistMap } from "../bar/checklist-map.ts";

describe("checklist map (tests/bar/cad/checklist-map.json)", () => {
  const map = loadChecklistMap();

  it("reads the thirty items of the checklist", () => {
    expect(checklistItems()).toEqual(Array.from({ length: 30 }, (_, i) => `K${String(i + 1).padStart(2, "0")}`));
  });

  it("gives every item exactly one step", () => {
    expect(checklistMapProblems(map)).toEqual([]);
  });

  it("fails on an item with no step, two steps, or a step that builds no control", () => {
    const without = { items: map.items.filter((e) => e.item !== "K13") };
    expect(checklistMapProblems(without)).toEqual(["K13 has no step"]);
    const twice = { items: [...map.items, { item: "K13", step: "5.3" as const, last_control: "x" }] };
    expect(checklistMapProblems(twice)).toEqual(["K13 has 2 steps: 5.2, 5.3"]);
    const wrong = { items: map.items.map((e) => (e.item === "K13" ? { ...e, step: "9.9" as never } : e)) };
    expect(checklistMapProblems(wrong)).toEqual(["K13: 9.9 is not a step that builds the workspace"]);
    const unknown = { items: [...map.items, { item: "K31", step: "5.3" as const, last_control: "x" }] };
    expect(checklistMapProblems(unknown)).toEqual(["K31 is not an item of the checklist"]);
  });

  it("names only checklist items in what earlier steps add later", () => {
    for (const e of map.added_later) expect(checklistItems()).toContain(e.item);
  });

  it("answers with the items of one step", () => {
    expect(itemsOf("5.1", map)).toEqual(["K25"]);
  });
});
