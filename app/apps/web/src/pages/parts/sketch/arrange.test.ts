import { describe, expect, it } from "vitest";
import { through, type Box } from "./arrange.ts";
import type { Sheet } from "./frame.ts";
import { geometryOf, runsOf, type Geo } from "./geom.ts";
import { sketchFields, type Constraint, type P2 } from "./model.ts";
import { dimensionPaths, labelAt, layOut, numbersReach, type Plan } from "./paint.ts";

// The electronics sled's battery cradle with the two places of its strap slots taken out, as `s-parts-sketch` opens it.
const box = (ids: readonly string[], lines: readonly string[], [x0, y0, x1, y1]: readonly [number, number, number, number]) => [
  ...([[x0, y0], [x1, y0], [x1, y1], [x0, y1]] as P2[]).map((at, i) => ({ id: ids[i]!, type: "point", at })),
  ...lines.map((id, i) => ({ id, type: "line", start: ids[i]!, end: ids[(i + 1) % 4]! })),
];
const CRADLE = sketchFields({
  on: { plane: "xy" },
  entities: [
    ...box(["p63", "p64", "p65", "p66"], ["l67", "l68", "l69", "l70"], [78, 18, 148, 20]),
    ...box(["p76", "p77", "p78", "p79"], ["l80", "l81", "l82", "l83"], [78, -20, 148, -18]),
    ...box(["p91", "p92", "p93", "p94"], ["l95", "l96", "l97", "l98"], [107, 10.5, 119, 13.5]),
    ...box(["p108", "p109", "p110", "p111"], ["l112", "l113", "l114", "l115"], [107, -13.5, 119, -10.5]),
    { id: "p89", type: "point", at: [113, 18] },
    { id: "p105", type: "point", at: [113, 12] },
    { id: "l104", type: "line", start: "p91", end: "p93", construction: true },
  ],
  constraints: [
    { id: "k71", type: "horizontal", of: ["l67"] },
    { id: "k90", type: "midpoint", of: ["p89", "l67"] },
    { id: "k99", type: "horizontal", of: ["l95"] },
    { id: "k125", type: "equal", of: ["l95", "l112"] },
  ],
  dimensions: [
    { id: "d127", type: "distance", of: ["p64", "y_axis"], along: "shortest", value: "= params.sled_length - 2 mm" },
    { id: "d128", type: "length", of: ["l67"], value: "= params.wall_length" },
    { id: "d129", type: "length", of: ["l68"], value: "2 mm" },
    { id: "d130", type: "distance", of: ["p63", "p79"], along: "y", value: "36 mm" },
    { id: "d131", type: "length", of: ["l95"], value: "12 mm" },
    { id: "d132", type: "length", of: ["l96"], value: "3 mm" },
  ],
});
const ALL = geometryOf(CRADLE, null);

/** The canvas in a window of this size, as the sled is framed in it: its pixels for a millimetre and where the origin is. */
const WINDOWS = { "1280x800": [638, 460, 3.31, 61, 226], "1440x900": [798, 560, 4.14, 76, 275], "1536x1024": [893, 640, 4.64, 85, 314] } as const;
const sheetOf = ([w, h, scale, x, y]: readonly [number, number, number, number, number]): Sheet => ({ w, h, scale, to: (p) => ({ x: x + p[0] * scale, y: y - p[1] * scale }), from: (a, b) => [(a - x) / scale, (y - b) / scale] });

/** The field of a new size from the middle line to the upper slot, its number left of it. */
const FIELD: Plan["field"] = { id: null, dimension: { type: "distance", of: ["p105", "x_axis"] }, offset: [-13, 0], text: "12 mm", why: null, twice: false };
const plan = (sheet: Sheet, over: Partial<Plan> = {}): Plan => ({ fields: CRADLE, sheet, units: "mm", labels: {}, field: FIELD, shown: CRADLE.constraints.filter((c) => c.of.includes("l67")), near: "l67", covered: [{ x: sheet.w - 110, y: 14, w: 100, h: 100 }], ...over });

/** What stands on the sheet, in pixels. */
function seen(p: Plan) {
  const laid = layOut(p, ALL);
  const at = (c: { x: number; y: number }, w: number, h: number): Box => ({ at: [c.x, c.y], half: [w / 2, h / 2] });
  const lines = p.fields.dimensions.map((d) => ({ id: d.id, lines: laid.linesFor(d)! }));
  const segs = (d: string) => d.split("M").filter(Boolean).flatMap((run) => {
    const q = run.replace("Z", "").split("L").map((s) => s.trim().split(" ").map(Number) as unknown as P2);
    return q.slice(1).map((b, i) => ({ a: q[i]!, b }));
  });
  return {
    laid,
    chips: lines.map(({ id, lines: l }) => ({ id, box: at(labelAt(p.sheet, l)!, 24, 24) })),
    lines: lines.map(({ id, lines: l }) => {
      const d = dimensionPaths(p.sheet, l);
      return { id, line: segs(d.line), arrows: segs(d.arrows), witness: segs(d.witness) };
    }),
    marks: laid.marks.map((m, i) => ({ ...m, box: at(laid.spots[i]!, 24, 24) })),
    field: laid.typed === null ? null : at(laid.typed, 84, 30),
  };
}
/** The plate the cradle stands on, as it is seen behind the sketch: 150 x 58 mm. */
const PLATE = ([[0, -29], [150, -29], [150, 29], [0, 29]] as P2[]).map((a, i, all) => ({ a, b: all[(i + 1) % 4]! }));
/** One lies along the other and is nearer to it than this. */
const along = (p: { a: P2; b: P2 }, q: { a: P2; b: P2 }, near: number): boolean =>
  ([0, 1] as const).some((k) => {
    const o = k === 0 ? 1 : 0;
    const level = [p, q].every((s) => Math.abs(s.a[o] - s.b[o]) < 0.01);
    return level && Math.abs(p.a[o] - q.a[o]) < near && Math.min(Math.max(p.a[k], p.b[k]), Math.max(q.a[k], q.b[k])) - Math.max(Math.min(p.a[k], p.b[k]), Math.min(q.a[k], q.b[k])) > 1;
  });
const px = (sheet: Sheet, p: P2): P2 => [sheet.to(p)!.x, sheet.to(p)!.y];
const curves = (sheet: Sheet) => [...ALL.values()].filter((g: Geo) => g.builtIn !== true && g.kind !== "point").map((g) => ({ id: g.id, segs: runsOf(g).flatMap((r) => r.slice(1).map((b, i) => ({ a: px(sheet, r[i]!), b: px(sheet, b) }))) }));
const over = (a: Box, b: Box): boolean => [0, 1].every((k) => Math.abs(a.at[k]! - b.at[k]!) < a.half[k]! + b.half[k]!);

describe.each(Object.entries(WINDOWS))("the cradle in a window of %s", (_, size) => {
  const sheet = sheetOf(size);
  const s = seen(plan(sheet));

  it("has no number on a line of the drawing, nor on another number", () => {
    for (const c of s.chips) {
      for (const g of curves(sheet)) expect(g.segs.some((q) => through(q, c.box)), `${c.id} on ${g.id}`).toBe(false);
      for (const o of s.chips) if (o !== c) expect(over(c.box, o.box), `${c.id} on ${o.id}`).toBe(false);
      for (const l of s.lines) if (l.id !== c.id) expect([...l.line, ...l.arrows].some((q) => through(q, c.box)), `${c.id} on the line of ${l.id}`).toBe(false);
    }
  });

  it("has the marks of the wall against the wall, and on no number, line or arrow", () => {
    expect(s.marks.map((m) => [m.type, m.of])).toEqual([["horizontal", "l67"], ["midpoint", "l67"]]);
    for (const m of s.marks) {
      // Against it: no wider a gap than the line itself.
      const wall = { at: m.box.at, half: [m.box.half[0], m.box.half[1] + 2] as P2 };
      expect(through({ a: px(sheet, [78, 18]), b: px(sheet, [148, 18]) }, wall), m.type).toBe(true);
      for (const g of curves(sheet)) if (g.id !== "l67") expect(g.segs.some((q) => through(q, m.box)), `${m.type} on ${g.id}`).toBe(false);
      for (const c of [...s.chips.map((x) => x.box), s.field!, ...s.marks.filter((o) => o !== m).map((o) => o.box)]) expect(over(m.box, c), m.type).toBe(false);
      for (const l of s.lines) expect([...l.line, ...l.arrows].some((q) => through(q, m.box)), `${m.type} on ${l.id}`).toBe(false);
    }
  });

  it("has the marks of the wall away from the slot beside it and from what measures that", () => {
    for (const m of s.marks) {
      const wide = { at: m.box.at, half: [m.box.half[0] + 8, m.box.half[1] + 8] as P2 };
      for (const g of curves(sheet)) if (!["l67", "l68", "l69", "l70"].includes(g.id)) expect(g.segs.some((q) => through(q, wide)), `${m.type} near ${g.id}`).toBe(false);
      for (const c of [...s.chips.filter((x) => x.id !== "d128").map((x) => x.box), s.field!]) expect(over(wide, c), m.type).toBe(false);
      for (const l of s.lines) if (l.id !== "d130") expect([...l.line, ...l.arrows].some((q) => through(q, wide)), `${m.type} near the line of ${l.id}`).toBe(false);
    }
  });

  it("has no dimension line along an edge of the part behind it, or of the drawing", () => {
    const there = [...PLATE.map(({ a, b }) => ({ id: "the plate", segs: [{ a: px(sheet, a), b: px(sheet, b) }] })), ...curves(sheet)];
    for (const l of seen(plan(sheet, { behind: PLATE })).lines) for (const g of there) expect(l.line.some((p) => g.segs.some((q) => along(p, q, 7))), `${l.id} along ${g.id}`).toBe(false);
  });

  it("has the open field beside its dimension: off the drawing, the numbers and its own arrows", () => {
    const [from, to] = [px(sheet, [100, 0]), px(sheet, [100, 12])];
    expect(through({ a: from, b: to }, s.field!)).toBe(false);
    for (const g of curves(sheet)) expect(g.segs.some((q) => through(q, s.field!)), g.id).toBe(false);
    for (const c of s.chips) expect(over(s.field!, c.box), c.id).toBe(false);
    // Near enough to be read with it.
    expect(Math.abs(s.field!.at[0] - from[0]) - 42).toBeLessThan(50);
    expect(Math.abs(s.field!.at[1] - (from[1] + to[1]) / 2)).toBeLessThan(60);
  });

  it("says what its numbers reach, for the view to take in with the drawing: every one of them", () => {
    const room: P2 = [sheet.w * 0.8, sheet.h * 0.7];
    const drawn: P2[] = [[0, -29], [150, 29]];
    const reach = [...drawn, ...numbersReach({ fields: CRADLE, units: "mm", labels: {}, behind: PLATE }, ALL, drawn, room)];
    const [x, y] = [0, 1].map((k) => [Math.min(...reach.map((p) => p[k]!)), Math.max(...reach.map((p) => p[k]!))] as P2) as [P2, P2];
    // The view fitted to that.
    const scale = Math.min(room[0] / (x[1] - x[0]), room[1] / (y[1] - y[0]));
    const fitted = sheetOf([sheet.w, sheet.h, scale, sheet.w / 2 - ((x[0] + x[1]) / 2) * scale, sheet.h / 2 + ((y[0] + y[1]) / 2) * scale]);
    const all = seen(plan(fitted, { field: null, shown: [], behind: PLATE }));
    // The cube stands in the corner: no line of a dimension runs into it.
    const cube: Box = { at: [sheet.w - 60, 64], half: [58, 58] };
    for (const l of all.lines) expect([...l.line, ...l.arrows, ...l.witness].some((q) => through(q, cube)), l.id).toBe(false);
    for (const c of all.chips) {
      expect(c.box.at[0] - c.box.half[0], c.id).toBeGreaterThan(0);
      expect(c.box.at[0] + c.box.half[0], c.id).toBeLessThan(sheet.w);
      expect(c.box.at[1] - c.box.half[1], c.id).toBeGreaterThan(0);
      expect(c.box.at[1] + c.box.half[1], c.id).toBeLessThan(sheet.h);
    }
    expect(y[1]).toBeGreaterThan(29);
  });

  it("does not move the other numbers for what is pointed at, and keeps them off what stands over the view", () => {
    const rest = seen(plan(sheet, { shown: [], near: null }));
    expect(rest.chips).toEqual(s.chips);
    const cube: Box = { at: [sheet.w - 60, 64], half: [50, 50] };
    for (const c of s.chips) expect(over(c.box, cube), c.id).toBe(false);
  });
});

describe("where things stand", () => {
  const sheet = sheetOf(WINDOWS["1280x800"]);
  it("leaves a number where a person has put it, and the others go round it", () => {
    const first = seen(plan(sheet, { field: null }));
    const taken = first.chips.find((c) => c.id === "d128")!.box;
    const at = sheet.from(...(taken.at as [number, number]))!;
    const put = seen(plan(sheet, { field: null, labels: { d130: [at[0] - 78, at[1]] } }));
    expect(put.chips.find((c) => c.id === "d130")!.box.at[0]).toBeCloseTo(taken.at[0]);
    expect(put.chips.find((c) => c.id === "d130")!.box.at[1]).toBeCloseTo(taken.at[1]);
    for (const c of put.chips) if (c.id !== "d130") expect(over(c.box, taken), c.id).toBe(false);
  });
  it("keeps a place through a drag for as long as it is free", () => {
    const p = plan(sheet, { field: null });
    const { kept, offsetOf } = layOut(p, ALL);
    const nudged = geometryOf({ ...CRADLE, entities: CRADLE.entities.map((e) => (e.type === "point" && (e.at as P2)[0] >= 107 && (e.at as P2)[0] <= 119 ? { ...e, at: [(e.at as P2)[0] + 3, (e.at as P2)[1]] as P2 } : e)) }, null);
    const next = layOut(p, nudged, kept);
    for (const [id, place] of kept) expect(next.kept.get(id), id).toBe(place);
    expect(next.offsetOf("d131")[1]).toBeCloseTo(offsetOf("d131")[1]);
  });
  it("leaves the short side of a slot to be taken hold of, with its marks at its end", () => {
    for (const at of Object.values(WINDOWS)) {
      const p = plan(sheetOf(at), { field: null, shown: CRADLE.constraints.filter((c) => c.of.includes("l95")), near: "l95" });
      const { marks } = seen(p);
      expect(marks.map((m) => m.of)).toEqual(["l95", "l95", "l112"]);
      for (const m of marks) {
        const [a, b] = ALL.get(m.of)!.kind === "line" ? [px(p.sheet, (ALL.get(m.of) as { a: P2 }).a), px(p.sheet, (ALL.get(m.of) as { b: P2 }).b)] : [];
        expect(through({ a: a!, b: b! }, m.box)).toBe(false);
        expect(Math.hypot(Math.max(0, a![0] - m.box.at[0], m.box.at[0] - b![0]), m.box.at[1] - a![1]), m.type).toBeLessThan(80);
      }
    }
  });
  it("shows every mark of a sketch, none over another", () => {
    const all = seen(plan(sheet, { field: null, shown: CRADLE.constraints as readonly Constraint[], near: null }));
    expect(all.marks).toHaveLength(5);
    for (const m of all.marks) for (const o of all.marks) if (o !== m) expect(over(m.box, o.box)).toBe(false);
  });
  it("ties a mark to its thing by a line where it stands off from it, and only there", () => {
    const { ties, spots, marks } = seen(plan(sheet, { field: null, shown: CRADLE.constraints, near: null })).laid;
    expect(ties.some((t) => t !== "")).toBe(true);
    for (const [i, m] of marks.entries()) {
      const g = ALL.get(m.of) as unknown as { a: P2; b: P2 };
      const near = ALL.get(m.of)!.kind === "line" ? through({ a: px(sheet, g.a), b: px(sheet, g.b) }, { at: [spots[i]!.x, spots[i]!.y], half: [22, 22] }) : false;
      if (near) expect(ties[i], m.id).toBe("");
      else if (ties[i] !== "") expect(ties[i]!.startsWith(`M${spots[i]!.x.toFixed(2)} ${spots[i]!.y.toFixed(2)}L`)).toBe(true);
    }
  });
});
