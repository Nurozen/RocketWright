/** The `s-parts-*` drives refuse to capture a page that is not in the state their surface describes. */
import { describe, expect, it } from "vitest";
import type { DriveContext } from "../capture/hooks.ts";
import { cannedSteps, openPart, requireAgentWork, requireParts, requireSketch, requireTold, requireTooLarge, type AgentWork, type DialogState, type PartsState, type SketchState } from "../capture/surfaces/parts.ts";
import { loadSurfaces } from "../bar/surfaces.ts";
import { surfaceScript } from "../bar/visual.ts";

const right: PartsState = {
  open: "sled",
  tabs: [{ part: "sled", name: "Sled", state: "current", open: true }],
  features: [
    { name: "Plate", kind: "extrude", status: "ok" },
    { name: "Fillet edges", kind: "fillet", status: "ok" },
  ],
  params: [{ name: "sled_length", value: "150 mm" }],
  view: { part: "sled", state: "ready", looking: "iso", name: "Sled" },
};
const want = { open: "sled", features: 2, params: ["sled_length"] };

describe("a Parts drive", () => {
  it("takes the page as its surface describes it, and throws on anything else", () => {
    expect(() => requireParts(right, want)).not.toThrow();
    const wrong: [Partial<PartsState>, string][] = [
      [{ open: "carrier" }, "the open part is carrier"],
      [{ view: null }, "the view shows none"],
      [{ view: { ...right.view!, part: "carrier" } }, "the view shows carrier"],
      [{ features: right.features.slice(1) }, "sled lists 1 features, not 2"],
      [{ features: [right.features[0]!, { ...right.features[1]!, status: "failed" }] }, "not built: Fillet edges (failed)"],
      [{ params: [] }, "the parameters are"],
      [{ params: [{ name: "sled_length", value: "" }] }, "sled_length shows no value"],
    ];
    for (const [change, says] of wrong) expect(() => requireParts({ ...right, ...change }, want), says).toThrow(says);
  });

  it("throws when Design has no Parts tab, as with the setting off", async () => {
    const page = { evaluate: async () => false } as unknown as DriveContext["page"];
    await expect(openPart({ page } as DriveContext, "sled")).rejects.toThrow("Design has no Parts tab");
  });

  it("holds the fillet dialog to what its surface shows", () => {
    const dialog: DialogState = {
      title: "Fillet edges",
      state: "failed",
      refs: ["Outer top edge of the right wall"],
      fields: [{ name: "radius", value: "1.5 mm" }],
      said: "Too large: “Wall tops, inside” leaves 1 mm of the top face. Use 0.999 mm, which builds",
      tag: "R 0.999 mm",
      preview: true,
      notApplied: "Preview at 0.999 mm · not applied",
    };
    expect(() => requireTooLarge(dialog, "radius", "1.5 mm")).not.toThrow();
    const wrong: [Partial<DialogState>, string][] = [
      [{ fields: [{ name: "radius", value: "1 mm" }] }, "radius reads 1 mm"],
      [{ refs: [] }, "not in words: nothing"],
      [{ refs: ["f135:side:l80|f135:end"] }, "not in words"],
      [{ refs: ["An edge"] }, "not in words"],
      [{ said: "It could not be built." }, "the dialog says It could not be built."],
      [{ tag: "R 1.5 mm" }, 'the tag on the model says "R 1.5 mm"'],
      [{ preview: false }, "not applied"],
      [{ notApplied: "Preview · not applied" }, "not which size it shows"],
    ];
    for (const [change, says] of wrong) expect(() => requireTooLarge({ ...dialog, ...change }, "radius", "1.5 mm"), says).toThrow(says);
  });

  it("holds the sketch to both colours, what is left to settle and the size that is being typed", () => {
    const sketch: SketchState = { name: "Battery cradle", plane: "on Sled plate, top", status: "under", freedom: 2, curves: { full: 8, under: 10 }, legend: ["Fully constrained", "Under-constrained"], marks: ["horizontal"], field: "12 mm", buttons: ["confirm", "cancel", "tool.line", "tool.rectangle", "tool.dimension"], featureTools: false };
    const need = { name: "Battery cradle", freedom: 2, field: "12 mm" };
    expect(() => requireSketch(sketch, need)).not.toThrow();
    const wrong: [Partial<SketchState>, string][] = [
      [{ name: "Rail ends" }, "the open sketch is Rail ends"],
      [{ status: "full", freedom: 0 }, "with 0 degrees of freedom, not 2"],
      [{ curves: { under: 18 } }, 'in the colour of "full"'],
      [{ legend: [] }, "no legend"],
      [{ marks: [] }, "no constraint shows its mark"],
      [{ field: "" }, "field reads nothing"],
      [{ featureTools: true }, "the feature tools are still there"],
      [{ buttons: ["confirm", "tool.line"] }, "not in view: cancel, tool.rectangle, tool.dimension"],
    ];
    for (const [change, says] of wrong) expect(() => requireSketch({ ...sketch, ...change }, need), says).toThrow(says);
  });

  it("holds the agent's surface to whose each step and feature is, and to the card's two rows", () => {
    const steps = [
      { title: "Move the wire hole", agent: false },
      { title: "Cut four flats", agent: true },
    ];
    const work: AgentWork = { marked: ["Flats"], legend: "Made by agent", history: [{ title: "Import", agent: false }, ...steps], cards: [{ title: "Cut four flats", rows: { expected: "1 body", measured: "1 body", "new issues": "None" }, picture: { w: 640, h: 224, ground: "#171c20" } }], picked: "You changed Wire hole position. The agent picked up your change.", yours: "Wire hole position · changed by you" };
    const need = { marked: ["Flats"], steps, changed: "Wire hole position" };
    expect(() => requireAgentWork(work, need)).not.toThrow();
    expect(() => requireAgentWork({ ...work, picked: "You changed Wire hole position, from 15 to 23 mm. The agent picked up your change." }, need)).not.toThrow();
    const wrong: [Partial<AgentWork>, string][] = [
      [{ history: steps.map((s) => ({ ...s, agent: false })) }, "the history ends with Move the wire hole, Cut four flats, not"],
      [{ marked: [] }, "marked as the agent's are none"],
      [{ marked: ["Flats", "Tube"] }, "marked as the agent's are Flats, Tube"],
      [{ cards: [] }, "the newest step card is missing"],
      [{ cards: [{ title: "Cut four flats", rows: { measured: "1 body" } }] }, "does not say what was expected"],
      [{ cards: [{ ...work.cards[0]!, picture: null }] }, "has no picture of the step"],
      // What the session drew before: smaller, and on a light ground.
      [{ cards: [{ ...work.cards[0]!, picture: { w: 320, h: 180, ground: "#171c20" } }] }, "has a picture of 320 x 180, not 640 wide and 112 to 224 high"],
      [{ cards: [{ ...work.cards[0]!, picture: { w: 640, h: 224, ground: "#ffffff" } }] }, "has a picture on #ffffff, not #171c20"],
      [{ cards: [{ ...work.cards[0]!, rows: { expected: "1 body", measured: "1 body" } }] }, "whether the step brought new issues"],
      [{ picked: "" }, "not that Wire hole position was picked up"],
      [{ yours: "" }, "marked on the model as the person's change is nothing"],
    ];
    for (const [change, says] of wrong) expect(() => requireAgentWork({ ...work, ...change }, need), says).toThrow(says);
  });

  it("holds a canned thread to the steps of the project's history and the numbers they measured", () => {
    for (const [page, part, titles] of [
      ["s-parts-studio", "sled", ["Battery walls", "Strap slots and rounded tops"]],
      ["s-parts-agent", "carrier", ["Cut the first flat", "Cut four flats"]],
    ] as const) {
      const told = cannedSteps(page);
      expect(told.map((t) => t.title)).toEqual(titles);
      // The seed makes those steps, under those numbers: the project opens on step 1.
      const seeded = loadSurfaces()[page].seed!.steps!;
      for (const t of told) expect(seeded[t.step - 2]).toMatchObject({ label: t.title, author: "agent", arguments: { part } });
      const history = told.map((t) => ({ seq: t.step, title: t.title, origin: "mcp" as const, parts: [{ part, features: [], numbers: { volume_mm3: t.volume } as never }] }));
      expect(() => requireTold(told, history, false)).not.toThrow();
      expect(() => requireTold(told, history.slice(1), false)).toThrow(/the history has "none"/);
      expect(() => requireTold(told, history.map((s) => ({ ...s, origin: "ui" as const })), false)).toThrow(/by ui/);
      const other = history.map((s) => ({ ...s, parts: [{ part, features: [], numbers: { volume_mm3: 1 } as never }] }));
      expect(() => requireTold(told, other, false)).toThrow(/measured 1/);
      expect(() => requireTold(told, other, true)).not.toThrow();
    }
  });

  it("exists for the part studio, the sketch, the fillet dialog and the agent's work", () => {
    expect(surfaceScript("s-parts-sketch")).not.toBeNull();
    expect(surfaceScript("s-parts-agent")).not.toBeNull();
    expect(surfaceScript("s-parts-studio")).not.toBeNull();
    expect(surfaceScript("s-parts-fillet")).not.toBeNull();
  });
});
