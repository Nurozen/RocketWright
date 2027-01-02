/** The marks of custom parts in the components tree: whose, how far built, and which are nowhere. */
import type { EvaluatedModel, schema } from "@rw/contracts";
import { beforeAll, describe, expect, it } from "vitest";
import type { Component } from "./placement.ts";
import { looseParts, partMarks } from "./partMarks.ts";
import { litCore, litFiles } from "./placementFixture.ts";

let model: EvaluatedModel;
beforeAll(async () => {
  model = (await litCore()).applyAndEval({ files: litFiles(), ops: [] });
});

const entry = (id: string, over: Partial<schema.PartEntry> = {}): schema.PartEntry => ({ id, name: id, state: "current", features: 1, numbers: null, ...over });
const step = (seq: number, part: string, origin: string) => ({ seq, title: "", origin, kind: "mutation", files: [{ path: `parts/${part}.part.toml`, status: "M" }] });
const history = (...steps: ReturnType<typeof step>[]) => ({ steps, revisions: [] }) as never;

describe("the mark of a custom part", () => {
  it("is on parts only, and says whose work the part is", () => {
    const marks = partMarks(model, [entry("carrier"), entry("sled")], history(step(1, "carrier", "mcp"), step(2, "sled", "mcp"), step(3, "sled", "ui")));
    expect([...marks.keys()].sort()).toEqual(["carrier", "light_strip", "sled"]);
    expect(marks.get("carrier")).toMatchObject({ author: "agent", build: "built", title: "Custom part, made by the agent." });
    expect(marks.get("sled")).toMatchObject({ author: "person", title: "Custom part, last changed by hand." });
    expect(marks.get("light_strip")).toMatchObject({ author: null, title: "Custom part." });
  });

  it("is not the person's for going back, to a step or to a snapshot", () => {
    const back = (seq: number, tool: string, title: string) => ({ ...step(seq, "sled", "ui"), tool, title });
    const of = (...steps: ReturnType<typeof step>[]) => partMarks(model, [entry("sled")], history(step(1, "sled", "mcp"), ...steps)).get("sled");
    const mine = step(2, "sled", "ui");
    const undo = back(3, "history_restore", "Restore step:1");
    expect(of(mine, undo)).toMatchObject({ author: "agent", title: "Custom part, made by the agent." });
    expect(of(mine, undo, back(4, "history_restore", "Restore step:2"))).toMatchObject({ author: "person", title: "Custom part, last changed by hand." });
    // Whose the part in a snapshot was, no step says.
    const copy = back(2, "snapshot_restore", "Restore the project from before an agent's turn");
    expect(of(copy)).toMatchObject({ author: null, title: "Custom part." });
    expect(of(copy, step(3, "sled", "mcp"))).toMatchObject({ author: "agent", title: "Custom part, last changed by the agent." });
  });

  it("says that it is being built, that it failed and why, and that it differs", () => {
    const list = [entry("carrier", { state: "pending" }), entry("sled", { state: "failed", state_message: "The cut leaves nothing." }), entry("light_strip", { state: "differs" })];
    const marks = partMarks(model, list, null as never);
    expect(marks.get("carrier")!.build).toBe("building");
    expect(marks.get("sled")).toMatchObject({ build: "failed", title: expect.stringContaining("The cut leaves nothing.") });
    expect(marks.get("light_strip")!.build).toBe("differs");
  });

  it("goes by the evaluated model until the list is in", () => {
    const waiting = { ...model, parts: { ...model.parts, carrier: { ...model.parts!["carrier"]!, status: "pending" as const } } } as EvaluatedModel;
    expect(partMarks(waiting, null, null as never).get("carrier")).toMatchObject({ build: "building", title: expect.stringContaining("mass is missing") });
    expect(partMarks(null, null, null as never).size).toBe(0);
  });

  it("says that a part is not where its placement puts it", () => {
    const lost = { ...model, components: model.components.map((c) => (c.id === "light_strip" ? { ...c, shape: { ...c.shape, mount: { ...(c.shape as schema.PlacedPart).mount!, status: "invalid" } } } : c)) } as EvaluatedModel;
    expect(partMarks(lost, null, null as never).get("light_strip")!.title).toContain("open Placement");
  });
});

describe("the parts that are not in the rocket", () => {
  it("are those that are neither placed nor used by another part", () => {
    const list = [entry("carrier"), entry("led", { name: "LED light" }), entry("screw", { used_by: ["carrier"] })];
    expect(looseParts(model.components as Component[], list, history(step(1, "led", "mcp")))).toMatchObject([{ document: "led", name: "LED light", mark: { author: "agent" } }]);
    expect(looseParts(model.components as Component[], null, null as never)).toEqual([]);
  });
});
