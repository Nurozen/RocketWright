import { describe, expect, it } from "vitest";
import { fitting, kindOfConstraint, marksOf, thingWords, constraintWords } from "./constrain.ts";
import { dimensionOf, linesOf, measure } from "./dims.ts";
import { arrange } from "./arrange.ts";
import { geometryOf } from "./geom.ts";
import { Draft, emptySketch } from "./model.ts";
import { FORMS, besideOf, newForm, sideOf, toolOf, twoCurves } from "./tools.ts";

const d = new Draft(emptySketch({ plane: "xy" }));
const [a, b, c, e, m] = [d.point([0, 0]), d.point([30, 0]), d.point([30, 20]), d.point([0, 20]), d.point([60, 5])] as const;
const sides = [d.line(a, b), d.line(b, c), d.line(c, e), d.line(e, a)] as const;
const circle = d.circle(m, 5);
const lean = d.line(a, c, true);
const rect = d.shape("rectangle", "Rectangle", [...sides]);
const f = { ...d.fields, shapes: d.fields.shapes.map((s) => ({ ...s, name: "Left wall" })) };
const all = geometryOf(f, null);
const g = (...ids: string[]) => ids.map((id) => all.get(id)!);

describe("what a dimension measures", () => {
  const of = (ids: string[], label: [number, number] | null = null) => dimensionOf(g(...ids), label);
  it("goes by what is picked: a line's length, a round one's diameter, how far apart, or the angle between", () => {
    expect(of([sides[0]])).toMatchObject({ type: "length", of: [sides[0]] });
    expect(of([circle])).toMatchObject({ type: "diameter" });
    expect(of([sides[0], sides[2]])).toMatchObject({ type: "distance" });
    expect(of([sides[0], lean])).toMatchObject({ type: "angle" });
    expect(of([a, m])).toMatchObject({ type: "distance", of: [a, m] });
    expect(of(["x_axis", m])).toMatchObject({ type: "distance", of: [m, "x_axis"] });
    expect(of([a])).toBeNull();
    expect(measure(of([sides[0], sides[2]])!, all)).toBeCloseTo(20);
    expect(measure(of([sides[0], lean], [20, 5])!, all)).toBeCloseTo((Math.atan2(20, 30) * 180) / Math.PI);
    expect(measure(of([circle])!, all)).toBe(10);
  });
  it("between two points is level, upright or straight, by where the number is put", () => {
    expect(of([a, m], [30, 30])!.along).toBe("x");
    expect(of([a, m], [-20, 2])!.along).toBe("y");
    expect(measure(of([a, m], [30, 30])!, all)).toBe(60);
  });
  it("stands outside the drawing, and two over one another stand apart", () => {
    const list = [
      { id: "d1", type: "length", of: [sides[0]], value: "30 mm" },
      { id: "d2", type: "distance", of: [a, b], along: "x", value: "30 mm" },
    ];
    const { offsets: at } = arrange({ all, gap: 0.1, view: null, covered: [] }, { chips: list.map((d) => ({ d, w: 30 })), marks: [], field: null, centre: [15, 10] });
    const [one, two] = [at.get("d1")!, at.get("d2")!];
    expect(one[1]).toBeLessThan(0);
    expect(two[1]).toBeLessThan(0);
    expect(Math.abs(one[1] - two[1])).toBeGreaterThan(1.9);
    const lines = linesOf(list[0]!, all, one, 0.1)!;
    expect(lines.line[0]![1]).toBeCloseTo(one[1]);
    expect(lines.arrows).toHaveLength(2);
  });
});

describe("constraints", () => {
  it("take what is picked in any order, and say when there is more to pick", () => {
    const fit = (type: string, ...ids: string[]) => fitting(kindOfConstraint(type), g(...ids));
    expect(fit("horizontal", sides[0])).toEqual({ of: [sides[0]] });
    expect(fit("parallel", sides[0])).toEqual({ more: true });
    expect(fit("coincident", sides[0], m)).toEqual({ of: [m, sides[0]] });
    expect(fit("concentric", sides[0])).toBeNull();
    // The origin and the axes stay where they are, so something else has to be held to them, whichever is picked first.
    expect(fit("midpoint", "origin")).toEqual({ more: true });
    expect(fit("midpoint", "origin", sides[0])).toEqual({ of: ["origin", sides[0]] });
    expect(fit("coincident", "origin", "x_axis")).toBeNull();
    expect(fit("fix", "origin")).toBeNull();
    expect(fit("tangent", circle, sides[0])).toEqual({ of: expect.arrayContaining([circle, sides[0]]) });
  });
  it("and what they are said of go by what a person calls them", () => {
    expect(thingWords(f, sides[1])).toBe("Left wall, side 2");
    expect(thingWords(f, circle)).toBe("Circle 1");
    expect(thingWords(f, m)).toBe("Centre of circle 1");
    expect(thingWords(f, b)).toBe("Corner of left wall, side 1 and left wall, side 2");
    expect(thingWords(f, "gone")).toBe("Something deleted");
    expect(constraintWords(f, { type: "midpoint", of: [m, "x_axis"] })).toBe("Midpoint · Centre of circle 1 and X axis");
    expect(rect).not.toBe("");
  });
  it("have a mark on each thing that needs one, and where the pointer is when it is on one of them", () => {
    const held = [{ id: "k1", type: "horizontal", of: [sides[0]] }, { id: "k2", type: "parallel", of: [sides[0], sides[2]] }, { id: "k3", type: "midpoint", of: [m, sides[1]] }, { id: "k4", type: "fix", of: ["gone"] }];
    expect(marksOf(held, all).map((x) => [x.id, x.of])).toEqual([["k1", sides[0]], ["k2", sides[0]], ["k2", sides[2]], ["k3", m]]);
    expect(marksOf(held, all, sides[1]).at(-1)).toEqual({ id: "k3", type: "midpoint", of: sides[1] });
  });
});

describe("the worker's tools", () => {
  it("a fillet is between the two curves of a corner that is picked, or of two that are", () => {
    expect(twoCurves(f, all, [b])).toEqual([sides[0], sides[1]]);
    expect(twoCurves(f, all, [sides[3], sides[0]])).toEqual([sides[3], sides[0]]);
    expect(twoCurves(f, all, [m])).toBeNull();
    const form = newForm(FORMS["fillet"]!, [b], all);
    expect(toolOf("fillet", form, { radius: "2 mm" }, f, all)).toEqual({ do: "fillet", of: [sides[0], sides[1]], radius: "2 mm" });
  });
  it("an offset goes to the side that is pointed at, and a mirror and the patterns wait for what they go by", () => {
    for (const id of [sides[0], circle]) for (const other of [false, true]) expect(sideOf(all.get(id)!, besideOf(all.get(id)!, other)), `${id} ${other}`).toBe(other);
    const form = newForm(FORMS["mirror"]!, [circle], all);
    expect(form.active).toBe("by");
    expect(toolOf("mirror", form, {}, f, all)).toBeNull();
    expect(toolOf("mirror", { ...form, picks: { of: [circle], by: [lean] } }, {}, f, all)).toEqual({ do: "mirror", of: [circle], line: lean });
    const turn = { ...newForm(FORMS["circular_pattern"]!, [circle], all), picks: { of: [circle], by: [a] } };
    expect(toolOf("circular_pattern", turn, { step: "90 deg" }, f, all)).toEqual({ do: "circular_pattern", of: [circle], center: a, count: 4, step: "90 deg" });
  });
});
