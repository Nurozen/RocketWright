import type { schema } from "@rw/contracts";
import { describe, expect, it } from "vitest";
import { dimensionOf, linesOf, measure } from "./dims.ts";
import { aimed, begin, clicked, ended, sketched, stepOf, type Drawing, type DrawTool, type Finished } from "./draw.ts";
import { boxed, extent, geometryOf, hits } from "./geom.ts";
import { lineEnd, placeAt, plain, rimAt, type Snap } from "./infer.ts";
import { Draft, emptySketch, type P2, type SketchFields } from "./model.ts";

const OPTIONS = { sides: 6, lettering: { text: "N42", font: "Liberation Sans", height: "8 mm", align: "center" } };
const empty = emptySketch({ plane: "xy" });
const all = (f: SketchFields) => geometryOf(f, null);
const said = (f: SketchFields) => f.constraints.map((c) => [c.type, ...c.of].join(" "));

/** Draws with clicks at these places, each held to what it is near unless `free`. */
function draw(fields: SketchFields, tool: DrawTool, places: P2[], { free = false, from = begin(tool) }: { free?: boolean; from?: Drawing } = {}): Finished {
  let d = from;
  let f = fields;
  let last: Finished | null = null;
  for (const p of places) {
    const got = clicked(f, d, aimed(d, p, { all: all(f), reach: 0.5 }, free), false, OPTIONS);
    if (got === null) throw new Error("it ended in nothing");
    if ("drawing" in got) d = got.drawing;
    else {
      last = got.finished;
      d = last.next;
      f = last.fields;
    }
  }
  return last!;
}
const types = (f: Finished) => f.fields.entities.map((e) => e.type);

describe("what the tools draw", () => {
  it("a rectangle, from either corner or from its middle, is four level and upright lines with a width and a height", () => {
    const r = draw(empty, "rectangle", [[20, 10], [0, 0.0]], { free: true });
    expect(types(r)).toEqual(["point", "point", "point", "point", "line", "line", "line", "line"]);
    expect(r.fields.entities[0]!.at).toEqual([0, 0]);
    expect(r.fields.constraints.map((c) => c.type)).toEqual(["horizontal", "vertical", "horizontal", "vertical"]);
    expect(r.sizes.map((s) => s.title)).toEqual(["Width", "Height"]);
    expect(r.fields.shapes).toMatchObject([{ name: "Rectangle 1", type: "rectangle" }]);
    const c = draw(empty, "center_rectangle", [[5, 5], [9, 8]], { free: true });
    expect(extent(all(c.fields))).toEqual({ min: [1, 2], max: [9, 8] });
    expect(c.fields.constraints.at(-1)!.type).toBe("midpoint");
    expect(c.fields.entities.at(-1)).toMatchObject({ type: "line", construction: true });
  });

  it("lines go on from one another until the outline is closed or something is clicked twice", () => {
    const r = draw(empty, "line", [[0, 0], [20, 0.1], [20.1, 10], [0, 0.2]]);
    // The start is on the origin, two sides are held level and upright, and the last ends where the first began.
    expect(types(r).filter((t) => t === "line")).toHaveLength(3);
    expect(types(r).filter((t) => t === "point")).toHaveLength(3);
    expect(said(r.fields).map((s) => s.split(" ")[0])).toEqual(["coincident", "horizontal", "vertical"]);
    expect(r.next).toEqual(begin("line"));
    const one = draw(empty, "line", [[5, 5], [9, 9]], { free: true });
    expect(one.next.chain).not.toBeNull();
    expect(stepOf(one.next)).toContain("Escape stops");
    expect(clicked(one.fields, one.next, plain([9, 9]), false, OPTIONS)).toBeNull();
  });

  it("an arc runs counter-clockwise whichever way it was clicked, about the middle that three places have", () => {
    for (const places of [[[10, 0], [0, 10], [7.07, 7.07]], [[0, 10], [10, 0], [7.07, 7.07]]] as P2[][]) {
      const f = draw(empty, "arc", places, { free: true }).fields;
      const arc = f.entities.find((e) => e.type === "arc")!;
      const at = (id: string) => f.entities.find((e) => e.id === id)!.at as P2;
      expect(at(arc.start!)).toEqual([10, 0]);
      expect(Math.hypot(...at(arc.center!))).toBeLessThan(0.05);
    }
    const c = draw(empty, "center_arc", [[0, 0], [5, 0], [0, 9]], { free: true }).fields;
    expect((c.entities[2]!.at as P2)[1]).toBeCloseTo(5);
    expect(() => draw(empty, "arc", [[0, 0], [10, 0], [5, 0]], { free: true })).toThrow();
  });

  it("a slot is two ends and two sides that touch, and goes along what its middle line was held to", () => {
    const s = draw(empty, "slot", [[5, 5], [25, 5.1], [15, 8]]).fields;
    expect(s.constraints.map((c) => c.type)).toEqual(["tangent", "tangent", "tangent", "tangent", "equal", "horizontal"]);
    expect(s.shapes[0]!.members.map((m) => s.entities.find((e) => e.id === m)!.type)).toEqual(["arc", "line", "arc", "line"]);
    expect(extent(all(s))).toEqual({ min: [expect.closeTo(2), expect.closeTo(2)], max: [expect.closeTo(28), expect.closeTo(8)] });
  });

  it("a polygon has its corners on a round guide and its sides equal, and turns with the corner that was clicked", () => {
    const f = draw(empty, "polygon", [[0, 0], [10, 0.1]]);
    const sides = f.fields.entities.filter((e) => e.type === "line");
    expect(sides).toHaveLength(6);
    expect(f.fields.entities.find((e) => e.type === "circle")).toMatchObject({ construction: true, radius: 10 });
    expect(said(f.fields).map((s) => s.split(" ")[0]).toSorted()).toEqual([...Array<string>(8).fill("coincident"), ...Array<string>(5).fill("equal")]);
    expect(extent(all(f.fields))!.max).toEqual([expect.closeTo(10, 6), expect.closeTo(10, 6)]);
    expect(f.sizes).toEqual([{ title: "Across corners", dimension: { type: "diameter", of: [f.fields.entities.find((e) => e.type === "circle")!.id] } }]);
    expect(f.fields.shapes).toEqual([{ id: expect.any(String), type: "polygon", name: "Polygon 1", members: sides.map((s) => s.id) }]);
  });

  it("an ellipse is a centre, an end of one axis and how far the other goes, and takes a size on each", () => {
    const f = draw(empty, "ellipse", [[0, 0], [20, 0.2], [3, 8]]);
    const e = f.fields.entities.at(-1)!;
    expect(e).toMatchObject({ type: "ellipse", minor_radius: 8 });
    expect(said(f.fields)).toEqual([expect.stringMatching(/^coincident p\d origin$/), `horizontal ${e.center} ${e.major}`]);
    const g = all(f.fields);
    const radius = dimensionOf([g.get(e.id)!], null)!;
    expect(radius).toEqual({ type: "radius", of: [e.id] });
    expect(measure(radius, g)).toBe(8);
    expect(linesOf(radius, g, [5, 0], 0.1)!.line.map((p) => p[1])).toEqual([expect.closeTo(0), expect.closeTo(8)]);
    expect(f.sizes.map((s) => measure(s.dimension, g))).toEqual([20, 8]);
    expect(clicked(empty, { ...begin("ellipse"), places: [plain([0, 0]), plain([9, 0])] }, plain([4, 0]), false, OPTIONS)).toBeNull();
  });

  it("a spline goes on until it is ended, clicked twice on one spot, or closed on its first point", () => {
    let d = begin("spline");
    for (const p of [[0, 5], [10, 8], [20, 5]] as P2[]) d = (clicked(empty, d, plain(p), false, OPTIONS) as { drawing: Drawing }).drawing;
    expect(stepOf(d)).toContain("closes it");
    const open = ended(empty, d, false, OPTIONS)!.finished;
    expect(open.fields.entities.at(-1)).toEqual({ id: "b4", type: "spline", through: ["p1", "p2", "p3"] });
    expect(clicked(empty, d, plain([20, 5]), false, OPTIONS)).toEqual({ finished: open });
    const first = aimed(d, [0.3, 5.2], { all: all(empty), reach: 0.5 }, false);
    expect(first.at).toEqual([0, 5]);
    expect((clicked(empty, d, first, false, OPTIONS) as { finished: Finished }).finished.fields.entities.at(-1)).toMatchObject({ closed: true });
    expect(ended(empty, { ...begin("spline"), places: [plain([0, 0])] }, false, OPTIONS)).toBeNull();
    // It is seen as it will be, before the solver has said anything.
    const seen = all(open.fields).get("b4")!;
    expect(seen.kind === "path" && seen.runs[0]!.some((p) => Math.hypot(p[0] - 10, p[1] - 8) < 1e-9)).toBe(true);
  });

  it("a text is put down with what its form says", () => {
    expect(draw(empty, "text", [[3, 4]], { free: true }).fields.entities).toEqual([{ id: "p1", type: "point", at: [3, 4] }, { id: "t2", type: "text", at: "p1", ...OPTIONS.lettering }]);
  });

  it("the size beside the pointer is that of what a click would make", () => {
    const d = { ...begin("circle"), places: [plain([0, 0])] };
    expect(sketched(d, plain([3, 4]), OPTIONS).sizes).toEqual([{ title: "Diameter", kind: "length", size: 10 }]);
    expect(sketched(begin("line"), plain([3, 4]), OPTIONS)).toEqual({ runs: [], sizes: [] });
    const slot = { ...begin("slot"), places: [plain([0, 0]), plain([10, 0])] };
    expect(sketched(slot, plain([4, 3]), OPTIONS).sizes.map((s) => s.size)).toEqual([10, 6]);
  });
});

describe("what a place is held to", () => {
  const d = new Draft(empty);
  const [a, b, c] = [d.point([0, 0]), d.point([20, 10]), d.point([50, 0])] as const;
  const line = d.line(a, b);
  const circle = d.circle(c, 10);
  const r = { all: all(d.fields), reach: 0.5 };
  const say = (s: Snap) => [s.on?.type, s.on?.of, s.way?.type, s.way?.of].filter((x) => x !== undefined).join(" ");

  it("is a point before a middle, a middle before the curve, and nothing far from all", () => {
    const at = (p: P2) => say(aimed(begin("point"), p, r, false));
    expect(at([20.2, 10.2])).toBe(`coincident ${b}`);
    expect(at([10.2, 5.1])).toBe(`midpoint ${line}`);
    expect(at([4.1, 2])).toBe(`coincident ${line}`);
    expect(at([50.1, 9.9])).toBe(`coincident ${circle}`);
    expect(at([30, 30])).toBe("");
    // The part's own middle and axes too.
    expect(at([-9, 0.2])).toBe("coincident x_axis");
  });

  it("is a way for a line: level, along or square to one beside it, and touching a round one", () => {
    const end = (from: P2, p: P2) => say(lineEnd(p, from, [], r));
    expect(end([2, 20], [12, 20.2])).toBe("horizontal");
    expect(end([2, 4], [12, 9.1])).toBe(`parallel ${line}`);
    expect(end([12, 7], [10, 11.05])).toBe(`perpendicular ${line}`);
    // From [50, 30] the circle is touched at an angle.
    const t = lineEnd([50 + 9.43, 3.33], [50, 30], [], r);
    expect(say(t)).toBe(`coincident ${circle} tangent ${circle}`);
    expect(Math.hypot(t.at[0] - 50, t.at[1])).toBeCloseTo(10);
    // Both level and on a curve: where they meet.
    expect(lineEnd([10.1, 5.2], [2, 5], [], r).at).toEqual([expect.closeTo(10), expect.closeTo(5)]);
  });

  it("is a rim that touches a line, or another round one", () => {
    expect(say(rimAt([45.6, 8.9], [40, 20], { all: all(d.fields), reach: 0.6 }))).toContain("tangent");
  });
});

describe("what is projected", () => {
  const j = (from: Record<string, string>) => ({ ...empty, entities: [{ id: "j1", type: "projected", from }] }) as unknown as SketchFields;
  const line: schema.PartSketchCurve = { type: "line", from: [0, 0], to: [10, 0] };
  it("is a line or a round one for what is put on it, and an outline takes nothing", () => {
    expect(geometryOf(j({ edge: "a" }), { points: { "j1.start": [0, 0] }, drawn: { j1: [line] } }).get("j1")).toMatchObject({ kind: "line", a: [0, 0], b: [10, 0] });
    // The kernel can go round an arc either way.
    const arc = geometryOf(j({ edge: "a" }), { points: {}, drawn: { j1: [{ type: "arc", center: [0, 0], radius: 5, from: [0, 5], to: [5, 0], ccw: false }] } }).get("j1");
    expect(arc).toMatchObject({ kind: "arc", a: [5, 0], b: [0, 5] });
    const face = { all: geometryOf(j({ face: "f" }), { points: {}, drawn: { j1: [line] } }), reach: 0.5 };
    expect(face.all.get("j1")).toMatchObject({ kind: "path", whole: true });
    expect(placeAt([5, 0.1], face).on?.of).not.toBe("j1");
  });
});

describe("pointing", () => {
  const d = new Draft(empty);
  const [a, b] = [d.point([0, 0]), d.point([20, 0])] as const;
  const line = d.line(a, b);
  const g = all(d.fields);
  it("finds a point before the curve through it, and the axes last", () => {
    expect(hits(g, [0.2, 0.1], 0.5).map((x) => x.id)).toEqual([a, "origin", line, "x_axis", "y_axis"]);
    expect(hits(g, [10, 0.6], 0.5)).toEqual([]);
  });
  it("takes by a box what is inside it, or what it touches", () => {
    expect(boxed(g, [-1, -1], [10, 1], "inside")).toEqual([a]);
    expect(boxed(g, [10, 1], [9, -1], "touch")).toEqual([line]);
  });
});
