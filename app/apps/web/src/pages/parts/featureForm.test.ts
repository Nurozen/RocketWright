import { describe, expect, it } from "vitest";
import type { Units } from "../../state/index.ts";
import { cannotSay, changedFields, featureForm, formProblems, isRequired, newValues, quantity, shownFields, shownNumber, writtenFields, type Values } from "./featureForm.ts";
import { formOf } from "./fixtures.ts";

const SI = "mm" as Units;
const extrude = formOf("extrude");
const plane = formOf("plane");
const fillet = formOf("fillet");
const keys = (form: typeof extrude, values: Values) => shownFields(form, values).map((f) => f.key);

describe("a form from a kind's definition", () => {
  it("has a field for each property, with its words and what it takes", () => {
    expect(fillet.fields).toMatchObject([
      { key: "edges", type: "refs", takes: ["edge", "face"], min: 1, max: Infinity, many: true, help: "The edges to round; a face stands for all of its edges." },
      { key: "radius", type: "quantity", dim: "length", positive: true, title: "Radius", help: "The radius of the round." },
      { key: "tangent_chain", type: "flag", initial: true },
      { key: "overflow", type: "choice", choices: [{ value: "keep_edges", label: "Keep edges", help: "Neighbouring edges stay where they are; it is an error if they cannot." }, { value: "roll_past" }] },
    ]);
    expect(plane.fields.find((f) => f.key === "points")).toMatchObject({ type: "refs", min: 3, max: 3, many: true });
    expect(plane.fields.find((f) => f.key === "base")).toMatchObject({ type: "refs", takes: ["plane", "face", "frame"], many: false });
    expect(plane.fields.find((f) => f.key === "offset")).toMatchObject({ positive: false });
    expect(extrude.fields.find((f) => f.key === "profiles")).toMatchObject({ type: "profiles", choices: [{ value: "material" }, { value: "every_region" }, { value: "regions" }] });
  });

  it("shows, wants and writes a field only while its rule holds", () => {
    const blind = { profiles: { sketch: "f1", pick: "material" }, distance: "5 mm", to: { face: "x" } };
    expect(keys(extrude, blind)).toEqual(["profiles", "operation", "extent", "distance", "flip", "start_offset"]);
    expect(keys(extrude, { ...blind, operation: "add", extent: "up_to_face" })).toEqual(["profiles", "operation", "bodies", "extent", "to", "to_offset", "flip", "start_offset"]);
    expect([isRequired(extrude, blind, "distance"), isRequired(extrude, { extent: "through_all" }, "distance")]).toEqual([true, false]);
    expect(writtenFields(extrude, blind, SI)).toEqual({ profiles: blind.profiles, distance: "5 mm" });
    expect(keys(plane, { by: "points" })).toEqual(["by", "points", "flip"]);
  });

  it("says which kinds need what it cannot ask for", () => {
    expect(formOf("sketch").beyond).toEqual(["entities", "constraints", "dimensions", "shapes"]);
    expect(cannotSay(formOf("sketch"))).toEqual([]);
    expect(cannotSay(featureForm("weave", { properties: { kind: {}, warp_threads: { type: "array", items: {} }, note: { type: "object" } }, required: ["kind", "warp_threads"] }))).toEqual(["Warp threads"]);
  });
});

describe("the values", () => {
  it("begin as the last of the kind had its sizes, else as the example has them", () => {
    expect(newValues(fillet, null, { edges: [{ edge: "a" }] })).toEqual({ edges: [{ edge: "a" }], radius: "5 mm", tangent_chain: true, overflow: "keep_edges" });
    expect(newValues(fillet, { radius: "2 mm", overflow: "roll_past" }, {})).toMatchObject({ edges: [], radius: "2 mm", overflow: "keep_edges" });
    expect(newValues(extrude, null, {})).not.toHaveProperty("profiles");
  });

  it("read a size with its unit, in the unit on display, or as an expression", () => {
    expect(quantity("12", "length", SI)).toBe("12 mm");
    expect(quantity(" 0.5 in ", "length", SI)).toBe("0.5 in");
    expect(quantity("= params.width / 2", "length", SI)).toBe("= params.width / 2");
    expect([quantity("=", "length", SI), quantity("wide", "length", SI), quantity("3 mm", "dimensionless", SI)]).toEqual([null, null, null]);
    expect(quantity("6", "dimensionless", SI)).toBe(6);
    expect(shownNumber("1.5 cm", "length", SI)).toBeCloseTo(15);
    expect(shownNumber("= 2 mm", "length", SI)).toBeNull();
  });

  it("say what is missing or will not do, and nothing of what may stay empty", () => {
    expect(formProblems(fillet, { edges: [], radius: "0 mm" }, SI)).toEqual({ edges: "Still to be picked.", radius: "It has to be more than zero." });
    expect(formProblems(plane, { by: "points", points: [{ vertex: "a" }] }, SI)).toEqual({ points: "Pick 3; 1 is picked." });
    expect(formProblems(extrude, { distance: "far" }, SI)).toEqual({ profiles: "Choose the sketch.", distance: "Give a value, such as 20 mm, or an expression that starts with =." });
    expect(formProblems(extrude, { profiles: { sketch: "f1" }, distance: "5 mm", operation: "add", bodies: [] }, SI)).toEqual({});
  });

  it("change nothing where only a label or a default differs", () => {
    const was = { edges: [{ edge: "a", label: "the long edge" }], radius: "1 mm" };
    const now = { edges: [{ edge: "a" }], radius: "1 mm", tangent_chain: true, overflow: "keep_edges" };
    expect(changedFields(fillet, now, was, SI)).toEqual({});
    expect(changedFields(fillet, { ...now, radius: "2" }, was, SI)).toEqual({ radius: "2 mm" });
    expect(changedFields(fillet, { ...now, edges: [{ edge: "a" }, { edge: "b" }] }, was, SI)).toEqual({ edges: [{ edge: "a" }, { edge: "b" }] });
  });
});
