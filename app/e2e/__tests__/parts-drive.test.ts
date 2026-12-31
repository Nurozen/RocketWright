/** The `s-parts-*` drives refuse to capture a page that is not in the state their surface describes. */
import { describe, expect, it } from "vitest";
import type { DriveContext } from "../capture/hooks.ts";
import { openPart, requireAgentWork, requireParts, requireTooLarge, type AgentWork, type DialogState, type PartsState } from "../capture/surfaces/parts.ts";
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
      said: "Radius 1.5 mm is too large for the faces beside its edges. It builds at 0.999 mm.",
      preview: true,
      notApplied: "Preview: not applied",
    };
    expect(() => requireTooLarge(dialog, "radius", "1.5 mm")).not.toThrow();
    const wrong: [Partial<DialogState>, string][] = [
      [{ fields: [{ name: "radius", value: "1 mm" }] }, "radius reads 1 mm"],
      [{ refs: [] }, "not in words: nothing"],
      [{ refs: ["f135:side:l80|f135:end"] }, "not in words"],
      [{ refs: ["An edge"] }, "not in words"],
      [{ said: "It could not be built." }, "the dialog says It could not be built."],
      [{ preview: false }, "not applied"],
    ];
    for (const [change, says] of wrong) expect(() => requireTooLarge({ ...dialog, ...change }, "radius", "1.5 mm"), says).toThrow(says);
  });

  it("holds the agent's surface to whose each step and feature is, and to the card's two rows", () => {
    const steps = [
      { title: "Move the wire hole", agent: false },
      { title: "Cut four flats", agent: true },
    ];
    const work: AgentWork = { marked: ["Flats"], legend: "Made by agent", history: [{ title: "Import", agent: false }, ...steps], cards: [{ title: "Cut four flats", rows: { expected: "1 body", measured: "1 body" } }] };
    const need = { marked: ["Flats"], steps };
    expect(() => requireAgentWork(work, need)).not.toThrow();
    const wrong: [Partial<AgentWork>, string][] = [
      [{ history: steps.map((s) => ({ ...s, agent: false })) }, "the history ends with Move the wire hole, Cut four flats, not"],
      [{ marked: [] }, "marked as the agent's are none"],
      [{ marked: ["Flats", "Tube"] }, "marked as the agent's are Flats, Tube"],
      [{ cards: [] }, "the newest step card is missing"],
      [{ cards: [{ title: "Cut four flats", rows: { measured: "1 body" } }] }, "does not say what was expected"],
    ];
    for (const [change, says] of wrong) expect(() => requireAgentWork({ ...work, ...change }, need), says).toThrow(says);
  });

  it("exists for the part studio, the fillet dialog and the agent's work", () => {
    expect(surfaceScript("s-parts-agent")).not.toBeNull();
    expect(surfaceScript("s-parts-studio")).not.toBeNull();
    expect(surfaceScript("s-parts-fillet")).not.toBeNull();
  });
});
