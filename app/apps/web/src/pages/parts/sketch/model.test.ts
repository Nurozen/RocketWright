import { describe, expect, it } from "vitest";
import { Draft, emptySketch, rebased, settled, sketchFields, standing, startable, toggleConstruction, without, type P2, type SketchFields, type Solved } from "./model.ts";
import { measured, sizeLabel, sizeText } from "./values.ts";

const solved = (over: Partial<Solved>): Solved => ({ status: "under", freedom: 1, points: {}, ...over });

/** A corner of two lines, one of them held level and sized. */
function corner(): { f: SketchFields; a: string; b: string; c: string; one: string; two: string } {
  const d = new Draft(emptySketch({ plane: "xy" }));
  const [a, b, c] = [d.point([0, 0]), d.point([10, 0]), d.point([10, 8])] as const;
  const [one, two] = [d.line(a, b), d.line(b, c)];
  d.constrain("horizontal", one);
  d.constrain("perpendicular", one, two);
  d.dimension({ type: "length", of: [one], value: "10 mm" });
  return { f: d.fields, a, b, c, one, two };
}

describe("a drawing", () => {
  it("gives each new thing an id that nothing has, and a shape a name of its own", () => {
    const f = sketchFields({ entities: [{ id: "p41", type: "point", at: [0, 0] }], shapes: [{ id: "s7", type: "slot", name: "Slot 1", members: [] }] });
    const d = new Draft(f);
    d.point([1, 1]);
    d.shape("slot", "Slot", []);
    expect(d.added).toEqual(["p42", "s43"]);
    expect(d.fields.shapes.at(-1)!.name).toBe("Slot 2");
    expect(f.entities).toHaveLength(1);
  });

  it("takes out with a thing what cannot be without it, and leaves the points others use", () => {
    const { f, a, b, c, one, two } = corner();
    const less = without(f, [one]);
    expect(less.entities.map((e) => e.id)).toEqual([b, c, two]);
    expect([less.constraints, less.dimensions]).toEqual([[], []]);
    // A point takes the curves that end on it.
    expect(without(f, [b]).entities).toEqual([]);
    expect(without(f, [f.constraints[0]!.id]).entities).toHaveLength(5);
    expect(a).not.toBe(b);
  });

  it("makes guides of what is picked, and curves again of what are all guides", () => {
    const { f, one, two, a } = corner();
    const some = toggleConstruction(f, [one, a]);
    expect(some.entities.filter((e) => e.construction === true).map((e) => e.id)).toEqual([one]);
    const all = toggleConstruction(some, [one, two]);
    expect(all.entities.filter((e) => e.construction === true)).toHaveLength(2);
    expect(toggleConstruction(all, [one, two]).entities.some((e) => e.construction === true)).toBe(false);
  });

  it("is written with its points and radii where the solver put them, and with the arcs that turned over exchanged", () => {
    const d = new Draft(emptySketch({ plane: "xy" }));
    const [c, s, e] = [d.point([0, 0]), d.point([1, 0]), d.point([0, 1])] as const;
    const [arc, circle, oval] = [d.arc(c, s, e), d.circle(c, 3), d.ellipse(c, s, 1)];
    // The radius of an edge that is projected is the edge's, and no field of the document.
    const rim = d.projected({ edge: "bore|fore", component: "bay" });
    const f = settled(d.fields, solved({ points: { [s]: [2, 0] }, radii: { [circle]: 4, [oval]: 1.5, [rim]: 12 }, turned: [arc] }));
    expect(f.entities).toMatchObject([{ at: [0, 0] }, { at: [2, 0] }, { at: [0, 1] }, { start: e, end: s }, { radius: 4 }, { minor_radius: 1.5 }, {}]);
    expect(f.entities.at(-1)).toEqual({ id: rim, type: "projected", from: { edge: "bore|fore", component: "bay" } });
  });

  it("stands by what is free, and in conflict where what fights is said of it", () => {
    const { f, one, two } = corner();
    const [k] = f.constraints;
    const at = standing(f, solved({ free: [two], rules: { [k!.id]: "conflicting" } }));
    expect([at.of(one), at.of(two), at.conflicts]).toEqual(["conflict", "under", [k!.id]]);
    expect(standing(f, null).of(one)).toBe("full");
  });

  it("gives the solver a start from which two lines on one another can be made square", () => {
    const d = new Draft(emptySketch({ plane: "xy" }));
    const p = (at: P2) => d.point(at);
    const [one, two] = [d.line(p([0, 0]), p([10, 0])), d.line(p([0, 5]), p([10, 5]))];
    expect(startable(d.fields)).toBe(d.fields);
    d.constrain("perpendicular", one, two);
    const f = startable(d.fields);
    expect(f.entities[4]).toMatchObject({ at: [10, 6] });
    // Lines that already cross are left as they are.
    expect(startable(f)).toBe(f);
  });

  it("keeps both changes when somebody else changed it: theirs, and what the person drew under ids that are free", () => {
    const { f: was, c, one } = corner();
    const mine = new Draft(was);
    mine.circle(mine.point([20, 20]), 2);
    const theirs = new Draft(without(was, [c]));
    const p = theirs.point([30, 0]);
    theirs.fields = { ...theirs.fields, dimensions: theirs.fields.dimensions.map((d) => ({ ...d, value: "12 mm" })) };
    const both = rebased(was, mine.fields, theirs.fields);
    expect(new Set(both.entities.map((e) => e.id)).size).toBe(both.entities.length);
    expect(both.entities.map((e) => e.type).toSorted()).toEqual(["circle", "line", "point", "point", "point", "point"]);
    expect(both.entities.find((e) => e.id === p)!.at).toEqual([30, 0]);
    expect(both.dimensions).toMatchObject([{ of: [one], value: "12 mm" }]);
    const circle = both.entities.find((e) => e.type === "circle")!;
    expect(both.entities.find((e) => e.id === circle.center)!.at).toEqual([20, 20]);
    // What was put on something they took away goes with it.
    const on = new Draft(was);
    on.constrain("horizontal", was.entities.at(-1)!.id);
    expect(rebased(was, on.fields, theirs.fields).constraints.map((k) => k.type)).toEqual(["horizontal"]);
  });
});

describe("a size as it is typed", () => {
  const params = ["wall", "gap"];
  it("is in the project's unit without one, and keeps the one it is given", () => {
    expect(sizeText("12", "length", "mm", params)).toEqual({ value: "12 mm" });
    expect(sizeText("0.5", "length", "in", params)).toEqual({ value: "0.5 in" });
    expect(sizeText("2 cm", "length", "in", params)).toEqual({ value: "2 cm" });
    expect(sizeText("30", "angle", "in", params)).toEqual({ value: "30 deg" });
    expect(sizeText("-3", "length", "mm", params)).toHaveProperty("why");
    expect(sizeText("", "length", "mm", params)).toHaveProperty("why");
  });
  it("can name parameters, with or without `=`, and says what is only a slip", () => {
    expect(sizeText("wall / 2 + 1 mm", "length", "mm", params)).toEqual({ value: "= params.wall / 2 + 1 mm" });
    expect(sizeText("= params.wall", "length", "mm", params)).toEqual({ value: "= params.wall" });
    expect(sizeText("rocket.params.tube", "length", "mm", params)).toEqual({ value: "= rocket.params.tube" });
    expect(sizeText("wall_", "length", "mm", params)).toHaveProperty("why");
    expect(sizeText("=", "length", "mm", params)).toMatchObject({ why: expect.stringContaining("= wall") });
  });
  it("is shown as it is measured, without its unit where the whole sheet is in one", () => {
    expect(measured(25.4, "length", "in")).toBe("1 in");
    expect(measured(12.34567, "length", "mm")).toBe("12.3457 mm");
    expect(sizeLabel(20, "length", "mm")).toBe("20");
    expect(sizeLabel(45, "angle", "mm")).toContain("45");
  });
});
