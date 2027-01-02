import type { PartStepRecord } from "@rw/contracts";
import { describe, expect, it } from "vitest";
import { agentMarks, agentWriting, changesBetween, expectedText, measuredText, newProblems, noticed, pickedUp, pickedUpText, resized, sizesSince, type Step } from "./coedit.ts";
import { plate } from "./fixtures.ts";

const step = (seq: number, origin: Step["origin"], over: Partial<Step> = {}): Step => ({ seq, id: `s${seq}`, ts: "", origin, title: `Step ${seq}`, files: [{ path: "parts/plate.part.toml", status: seq === 1 ? "A" : "M" }], model_hash: "", metrics: {} as never, ...over });
const did = (...features: PartStepRecord["features"]): { parts: PartStepRecord[] } => ({ parts: [{ part: "plate", features }] });
const history = (...steps: Step[]) => ({ steps, revisions: [] });
const doc = plate();
const marks = (...steps: Step[]) => Object.fromEntries(agentMarks(history(...steps), "plate", {}, doc.features));

describe("whose a feature is", () => {
  it("is the agent's for every feature of a part only the agent has touched, whether or not its steps say what they did", () => {
    expect(marks(step(1, "mcp"), step(2, "mcp"))).toEqual({ f1: "made", f4: "made", f5: "made" });
    expect(marks(step(1, "ui"))).toEqual({});
  });

  it("is nobody's to tell once two have written and one did not say what", () => {
    expect(marks(step(1, "mcp"), step(2, "ui"))).toEqual({});
    expect(marks(step(1, "ui"), step(2, "mcp"))).toEqual({});
    // What was said before still holds for those the unsaid step's own author had.
    expect(marks(step(1, "ui"), step(2, "mcp", did({ id: "f5", name: "", change: "added" })), step(3, "mcp"))).toEqual({ f5: "made" });
  });

  it("is the last one's to change it; a feature that only moved or came out otherwise keeps its owner", () => {
    const made = step(2, "mcp", did({ id: "f5", name: "", change: "added" }, { id: "f4", name: "", change: "changed" }, { id: "f1", name: "", change: "rebuilt" }));
    expect(marks(step(1, "ui"), made)).toEqual({ f4: "changed", f5: "made" });
    expect(marks(step(1, "ui"), made, step(3, "ui", did({ id: "f5", name: "", change: "changed" }, { id: "f4", name: "", change: "moved" })))).toEqual({ f4: "changed" });
  });

  it("stays as it was after an undo over what only the engine had done, a step with no files", () => {
    const made = step(2, "mcp", did({ id: "f5", name: "", change: "added" }));
    const back = step(4, "ui", { tool: "history_restore", title: "Restore step:2", files: [] });
    expect(marks(step(1, "ui"), made, step(3, "ui", { files: [{ path: "parts.lock", status: "M" }] }), back)).toEqual({ f5: "made" });
  });

  it("is nobody's to tell for what a snapshot put back, and stays as it was for the rest", () => {
    const back = (...features: PartStepRecord["features"]) => step(3, "ui", { tool: "snapshot_restore", title: "Restore the project from before an agent's turn", ...(features.length === 0 ? {} : did(...features)) });
    const made = step(2, "mcp", did({ id: "f4", name: "", change: "added" }, { id: "f5", name: "", change: "added" }));
    // The agent had f4 and f5: the copy has another f4. Who made that one, its step does not say.
    expect(marks(step(1, "ui"), made, back({ id: "f4", name: "", change: "changed" }))).toEqual({ f5: "made" });
    expect(marks(step(1, "mcp"), made, back({ id: "f4", name: "", change: "added" }))).toEqual({ f1: "made", f5: "made" });
    expect(marks(step(1, "mcp"), made, back())).toEqual({});
    // And it is the agent's again once the agent changes it.
    expect(marks(step(1, "ui"), made, back({ id: "f4", name: "", change: "changed" }), step(4, "mcp", did({ id: "f4", name: "", change: "changed" })))).toEqual({ f4: "made", f5: "made" });
  });

  it("does not count another part's steps, nor a fill", () => {
    expect(marks(step(1, "ui"), step(2, "mcp", { files: [{ path: "parts/ring.part.toml", status: "A" }] }), step(3, "watcher", { kind: "fill" }))).toEqual({});
    expect(marks(step(1, "mcp"), step(2, "ui", { kind: "fill" }))).toEqual({ f1: "made", f4: "made", f5: "made" });
  });
});

describe("what the page sees an agent do", () => {
  const now = plate({ revision: "r2", features: [{ ...doc.features[0]!, status: "failed", message: "broke" }, { ...doc.features[1]!, status: "suppressed" }, { id: "f9", name: "Hole", kind: "hole", status: "ok", fields: {} }] as never });

  it("is what was added, changed, switched off and deleted, not what broke by it", () => {
    expect(changesBetween(doc, now)).toEqual([
      { id: "f4", name: "Slab", change: "changed" },
      { id: "f9", name: "Hole", change: "added" },
      { id: "f5", name: "Rounded edge", change: "deleted" },
    ]);
  });

  it("goes under its last step, without what the page changed after it, and is nothing when somebody else wrote too", () => {
    const was = { doc, seq: 1 };
    const seen = { "step:4": { part: "plate", features: [{ id: "f4", name: "Slab", change: "changed" as const }] } };
    expect(noticed(was, now, history(step(1, "ui"), step(2, "mcp"), step(3, "mcp"), step(4, "ui")), seen)).toMatchObject({ step: 3, record: { features: [{ id: "f9" }, { id: "f5" }] } });
    expect(noticed(was, now, history(step(1, "ui"), step(2, "mcp"), step(3, "cli")), {})).toBeNull();
    expect(noticed(was, now, history(step(1, "ui"), step(2, "ui")), {})).toBeNull();
    // The session says it itself.
    expect(noticed(was, now, history(step(1, "ui"), step(2, "mcp", did())), {})).toBeNull();
  });

  it("has the problems that were not there before", () => {
    const problem = (message: string) => ({ code: "RW-W153", severity: "warning", message, path: "/features/f4" }) as never;
    expect(newProblems(plate({ diagnostics: [problem("old")] }), plate({ diagnostics: [problem("old"), problem("new")] }))).toEqual([problem("new")]);
  });
});

describe("the person's change the agent went on from", () => {
  const picked = (...steps: Step[]) => {
    const p = pickedUp(history(...steps), "plate", {});
    return p === null ? null : `${p.step.seq}: ${pickedUpText(p)}`;
  };
  const mine = did({ id: "f4", name: "Slab", change: "changed" }, { id: "f5", name: "Rounded edge", change: "rebuilt" });

  it("is their last step on the part while only the agent's came after it", () => {
    expect(picked(step(1, "ui"), step(2, "ui", mine))).toBeNull();
    expect(picked(step(1, "ui"), step(2, "ui", mine), step(3, "mcp"), step(4, "mcp"))).toBe("2: You changed Slab");
    expect(picked(step(1, "ui"), step(2, "ui", mine), step(3, "mcp"), step(4, "ui", mine))).toBeNull();
    // One that does not say what it did, or that somebody else made, is not guessed at.
    expect(picked(step(1, "ui", mine), step(2, "ui"), step(3, "mcp"))).toBeNull();
    expect(picked(step(1, "ui", mine), step(2, "watcher", mine), step(3, "mcp"))).toBeNull();
  });

  it("is none of theirs when a restore made it, of a step or of a snapshot", () => {
    for (const tool of ["snapshot_restore", "history_restore"]) {
      const back = step(3, "ui", { tool, title: tool === "history_restore" ? "Restore step:1" : "Restore the project from before an agent's turn", ...mine });
      expect(picked(step(1, "ui"), step(2, "mcp"), back, step(4, "mcp")), tool).toBeNull();
    }
  });

  it("counts what they only added where the agent had been at work before", () => {
    const added = did({ id: "f4", name: "Slab", change: "added" }, { id: "f5", name: "Rounded edge", change: "added" });
    expect(picked(step(1, "ui", added), step(2, "mcp"))).toBeNull();
    expect(picked(step(1, "mcp"), step(2, "ui", added), step(3, "mcp"))).toBe("2: You added Slab and 1 more");
  });

  it("is told with its number where that is all that changed, and the page saw it", () => {
    const slab = doc.features.find((f) => f.id === "f4")!;
    const now = (set: Record<string, unknown>) => ({ ...doc, features: doc.features.map((f) => (f === slab ? { ...f, fields: { ...f.fields, ...set } } : f)) });
    const steps = history(step(1, "ui"), step(2, "ui", mine), step(3, "mcp"));
    const seen = sizesSince({ doc, seq: 1 }, now({ distance: "6 mm" }), history(...steps.steps.slice(0, 2)))!;
    expect(seen).toEqual({ step: 2, sizes: { f4: { was: "4 mm", now: "6 mm" } } });
    expect(pickedUpText(pickedUp(steps, "plate", {}, { "step:2": seen.sizes })!)).toBe("You changed Slab, from 4 to 6 mm");
    expect(pickedUpText(pickedUp(steps, "plate", {}, { "step:2": { f4: { was: "4 mm", now: "1 in" } } })!)).toBe("You changed Slab, from 4 mm to 1 in");
    // Two steps at once, two numbers, or one that is worked out: nobody can say "from … to …".
    expect(sizesSince({ doc, seq: 1 }, now({ distance: "6 mm" }), steps)).toBeNull();
    for (const set of [{ distance: "6 mm", draft: "2 deg" }, { distance: "t * 2" }, {}]) expect(sizesSince({ doc, seq: 2 }, now(set), steps)).toBeNull();
    // A drawing's dimension moves its points with it.
    const sketch = (value: string, x: number) => ({ id: "f2", name: "Hole position", kind: "sketch", status: "ok", fields: { entities: [{ id: "p", at: [x, 0] }], dimensions: [{ id: "d1", name: "From end", value }] } }) as never;
    expect(resized(sketch("15 mm", 15), sketch("23 mm", 23))).toEqual({ was: "15 mm", now: "23 mm" });
    expect(resized(sketch("15 mm", 15), sketch("15 mm", 23))).toBeNull();
  });
});

describe("the sizes the session says a step changed", () => {
  const size = (name: string, kind: string, from: number | null, to: number | null, item?: string) => ({ name, kind, ...(item === undefined ? {} : { item }), from: from === null ? { expression: "= params.gone" } : { value: from }, to: to === null ? { expression: "= params.gone" } : { value: to } });
  const said = (record: Partial<PartStepRecord>, units: Parameters<typeof pickedUp>[4] = "mm", sizes = {}) => {
    const p = pickedUp(history(step(1, "ui"), step(2, "ui", { parts: [{ part: "plate", features: [], ...record }] }), step(3, "mcp")), "plate", {}, sizes, units);
    return p === null ? null : pickedUpText(p);
  };
  const hole = (...sizes: ReturnType<typeof size>[]) => ({ features: [{ id: "f4", name: "Wire hole position", change: "changed" as const, sizes }] });

  it("are in the sentence, in the project's units and by what they measure", () => {
    expect(said(hole(size("From end", "length", 15, 23, "d2")))).toBe("You changed Wire hole position, from 15 to 23 mm");
    expect(said(hole(size("From end", "length", 25.4, 1270)), "in")).toBe("You changed Wire hole position, from 1 to 50 in");
    expect(said(hole(size("From end", "length", 1200, 1300)))).toBe("You changed Wire hole position, from 1,200 to 1,300 mm");
    expect(said(hole(size("draft", "angle", 2, 3.5)), "in")).toBe("You changed Wire hole position, from 2 to 3.5°");
    expect(said(hole(size("count", "count", 3, 4)))).toBe("You changed Wire hole position, from 3 to 4");
  });

  it("go before what the page saw, and leave the sentence without numbers where there is no one pair", () => {
    const saw = { "step:2": { f4: { was: "1 mm", now: "2 mm" } } };
    expect(said(hole(size("From end", "length", 15, 23)), "mm", saw)).toContain("from 15 to 23 mm");
    expect(said({ features: [{ id: "f4", name: "Slab", change: "changed" }] }, "mm", saw)).toContain("from 1 to 2 mm");
    for (const many of [hole(), hole(size("a", "length", 1, 2), size("b", "length", 1, 2)), hole(size("a", "length", null, 2)), hole(size("a", "length", 1, null))]) expect(said(many, "mm", saw)).toBe("You changed Wire hole position");
  });

  it("are a parameter's own, which is no change of the features made with it", () => {
    expect(said({ params: [size("carrier_length", "length", 280, 300)] })).toBe("You changed carrier_length, from 280 to 300 mm");
    expect(said({ params: [size("a", "length", 1, 2), size("b", "length", 1, 2)] })).toBe("You changed a and 1 more");
    expect(said({})).toBeNull();
  });
});

describe("in words", () => {
  const numbers = { bodies: 2, volume_mm3: 6400, area_mm2: 1, center_mm: [0, 0, 0], min_mm: [-10, 0, 0], max_mm: [30, 40, 4] } as never;
  it("measures what was expected, in the project's units", () => {
    const expect_ = { bodies: 2, size_mm: [40, 40, 4], min_mm: [-10, 0, 0] } as never;
    expect(expectedText(expect_, "mm")).toBe("2 bodies · 40 × 40 × 4 mm · from (-10, 0, 0) mm");
    expect(measuredText(numbers, expect_, "mm")).toBe("2 bodies · 6,400 mm³ · 40 × 40 × 4 mm · from (-10, 0, 0) mm");
    expect(expectedText({ volume_mm3: 6400 }, "cm")).toBe("about 6.4 cm³");
    expect(measuredText({ ...(numbers as object), bodies: 0 } as never, null, "mm")).toBe("0 bodies");
  });

  it("names nobody but an agent on this very part as writing", () => {
    expect(agentWriting(undefined, "plate")).toBe(false);
    expect(agentWriting([{ part: "plate", origin: "mcp" }], "plate")).toBe(true);
    expect(agentWriting([{ part: "plate", origin: "ui" }, { part: "ring", origin: "mcp" }], "plate")).toBe(false);
  });
});
