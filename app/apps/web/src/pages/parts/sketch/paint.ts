/**
 * Where things are on the canvas. React draws the sketch by it; a frame of a
 * drag is drawn by it into the elements React made, because a render of the
 * whole sketch takes more of a frame than there is to spare.
 */
import type { Units } from "../../../state/types.ts";
import { arrange, CHIP_H, reachOf, type Box, type Chip, type Seg, type Typed } from "./arrange.ts";
import { marksOf, type Mark } from "./constrain.ts";
import { kindOf, linesOf, measure, sizeOf, type DimensionLines } from "./dims.ts";
import type { Sheet } from "./frame.ts";
import { dist, extent, mid, nearestOn, runsOf, type Geo, type Geometry } from "./geom.ts";
import type { Constraint, Dimension, P2, SketchFields, Solved } from "./model.ts";
import type { OpenField } from "./sketchUi.ts";
import { sizeLabel } from "./values.ts";

/** What is shown, whatever place it has. */
export interface Plan {
  readonly fields: SketchFields;
  readonly sheet: Sheet;
  readonly units: Units;
  /** Labels the person has put somewhere, from the middle of what they measure. */
  readonly labels: Readonly<Record<string, P2>>;
  readonly field: OpenField | null;
  /** The constraints that have their marks out. */
  readonly shown: readonly Constraint[];
  /** What is under the pointer, or was just now. */
  readonly near: string | null;
  /** What else stands over the sheet (canvas pixels). */
  readonly covered: readonly (XY & { w: number; h: number })[];
  /** The edges of the part that is seen behind it (mm, on the sheet). */
  readonly behind?: readonly Seg[] | undefined;
}

interface XY {
  x: number;
  y: number;
}

export interface Layout {
  /** A pixel, in mm. */
  readonly gap: number;
  readonly offsetOf: (id: string) => P2;
  /** What a dimension is drawn with, its number where it stands. */
  readonly linesFor: (d: Dimension) => DimensionLines | null;
  readonly marks: readonly Mark[];
  /** Where each of `marks` goes. */
  readonly spots: readonly XY[];
  /** From each of `marks` to its thing, where it could not stand against it; else nothing. */
  readonly ties: readonly string[];
  /** The middle of the open field. */
  readonly typed: XY | null;
  /** Where each thing stands among its own places. */
  readonly kept: ReadonlyMap<string, string>;
}

/** About as wide as a number's chip is (px): its text, its margins, and the sign that an expression sets it. */
const chipWidth = (text: string, by: boolean): number => Math.max(24, Math.ceil(text.length * 8.6 + 12 + (by ? 13 : 0)));

export const chipsOf = (fields: SketchFields, all: Geometry, units: Units, labels: Plan["labels"]): Chip[] => fields.dimensions.map((d) => ({ d, w: chipWidth(labelText(d, measure(d, all), units), d.value?.trimStart().startsWith("=") === true), ...(labels[d.id] === undefined ? {} : { put: labels[d.id]! }) }));

/** The open field as it is drawn (px): what is typed can be longer, and it does not move for that. */
function fieldSize({ id, dimension, twice }: OpenField, fields: SketchFields): { w: number; h: number } {
  if (twice) return { w: 274, h: 110 };
  const value = id === null ? "" : (fields.dimensions.find((d) => d.id === id)?.value ?? (dimension as Dimension).value ?? "");
  // One that is there has the button beside it that says whether it sets the size.
  return { w: Math.max(86, Math.min(30, value.length + 1) * 8.6 + 24) + (id === null ? 0 : 70), h: 32 };
}

/** `held` is where things stood in the frame before, for a drag not to have them jump about. */
export function layOut({ fields, sheet, units, labels, field, shown, near, covered, behind }: Plan, all: Geometry, held?: ReadonlyMap<string, string>): Layout {
  const gap = 1 / sheet.scale;
  const bounds = extent(all);
  const centre = bounds === null ? ([0, 0] as P2) : mid(bounds.min, bounds.max);
  const on = (x: number, y: number, w: number, h: number): Box | null => {
    const at = sheet.from(x, y);
    return at === null ? null : { at, half: [(w * gap) / 2, (h * gap) / 2] };
  };
  const view = on(sheet.w / 2, sheet.h / 2, sheet.w - 12, sheet.h - 12);
  const marks = marksOf(shown, all, near);
  const chips = chipsOf(fields, all, units, labels);
  const got = arrange(
    { all, gap, view, behind, covered: covered.flatMap((c) => on(c.x + c.w / 2, c.y + c.h / 2, c.w, c.h) ?? []) },
    {
      chips,
      marks: marks.map((m) => ({ ...m, centre })),
      field: field === null ? null : { d: { ...field.dimension, ...(field.id === null ? {} : { id: field.id }) } as Typed["d"], offset: field.offset, ...fieldSize(field, fields) },
      centre,
    },
    held,
  );
  const px = (p: P2): XY => sheet.to(p) ?? { x: -100, y: -100 };
  const tie = (g: Geo, from: P2): string => {
    const to = nearestOn(g, from);
    return dist(from, to) < 34 * gap ? "" : pathOf(sheet, [from, to]);
  };
  const offsetOf = (id: string): P2 => got.offsets.get(id) ?? [0, 0];
  const wide = new Map(chips.map((c) => [c.d.id, c.w]));
  return { gap, offsetOf, linesFor: (d) => linesOf(d, all, offsetOf(d.id), gap, [wide.get(d.id) ?? 0, CHIP_H]), marks, spots: got.marks.map(px), ties: got.marks.map((p, i) => tie(all.get(marks[i]!.of)!, p)), typed: got.field === null ? null : px(got.field), kept: got.kept };
}

/** What a sketch's numbers and their lines reach (mm), for the view to take in with `drawn`. They keep their size on the canvas, so it hangs on how far off `drawn` and they are seen from: here fitted in `room` pixels. */
export function numbersReach({ fields, units, labels, behind }: Pick<Plan, "fields" | "units" | "labels" | "behind">, all: Geometry, drawn: readonly P2[], room: P2): P2[] {
  const bounds = extent(all);
  const chips = chipsOf(fields, all, units, labels);
  let reach: P2[] = [];
  for (let pass = 0; pass < 3; pass++) {
    const every = [...drawn, ...reach];
    const [wide, tall] = [0, 1].map((k) => Math.max(...every.map((p) => p[k]!)) - Math.min(...every.map((p) => p[k]!))) as [number, number];
    const gap = Math.max(wide / room[0], tall / room[1]);
    if (chips.length === 0 || !(gap > 0) || !Number.isFinite(gap)) return [];
    reach = reachOf(chips, arrange({ all, gap, view: null, covered: [], behind }, { chips, marks: [], field: null, centre: bounds === null ? [0, 0] : mid(bounds.min, bounds.max) }), all, gap);
  }
  return reach;
}

export const pathOf = (sheet: Sheet, run: readonly P2[]): string => {
  let d = "";
  for (const [i, q] of run.entries()) {
    const s = sheet.to(q);
    if (s !== null) d += `${i === 0 ? "M" : "L"}${s.x.toFixed(2)} ${s.y.toFixed(2)}`;
  }
  return d;
};

export function dimensionPaths(sheet: Sheet, lines: DimensionLines): { witness: string; line: string; arrows: string } {
  /** Its tip is at one place, and it points to the other. */
  const arrow = ({ at, to }: { at: P2; to: P2 }): string => {
    const [a, b] = [sheet.to(at), sheet.to(to)];
    if (a === null || b === null) return "";
    const l = Math.hypot(b.x - a.x, b.y - a.y) || 1;
    const [ux, uy] = [(a.x - b.x) / l, (a.y - b.y) / l];
    return `M${a.x} ${a.y}L${a.x + ux * 9 - uy * 3} ${a.y + uy * 9 + ux * 3}L${a.x + ux * 9 + uy * 3} ${a.y + uy * 9 - ux * 3}Z`;
  };
  return { witness: lines.witness.map((w) => pathOf(sheet, w)).join(""), line: pathOf(sheet, lines.line), arrows: lines.arrows.map(arrow).join("") };
}

export const labelAt = (sheet: Sheet, lines: DimensionLines | null): XY | null => (lines === null ? null : sheet.to(lines.label));

/** Where the label of a driven dimension stands that has nothing to measure, and so no lines: at what it was put on. */
export function besideIt(sheet: Sheet, x: Dimension, all: Geometry): XY | null {
  const g = x.driven === true ? all.get(x.of[0]!) : undefined;
  const on = g?.kind === "point" ? g.at : g === undefined ? undefined : runsOf(g)[0]?.[0];
  const at = on === undefined ? null : sheet.to(on);
  return at === null ? null : { x: at.x, y: at.y - 24 };
}

/** What stands before the number. */
const PREFIX: Readonly<Record<string, string>> = { diameter: "⌀ ", radius: "R " };

export const NOT_MEASURABLE = "(not measurable)";
export const labelText = (x: Pick<Dimension, "type" | "driven">, size: number | null, units: Units): string => {
  if (size === null) return NOT_MEASURABLE;
  const t = `${PREFIX[x.type] ?? ""}${sizeLabel(size, kindOf(x), units)}`;
  return x.driven === true ? `(${t})` : t;
};

const set = (el: Element | null | undefined, name: string, value: string): void => {
  if (el != null && el.getAttribute(name) !== value) el.setAttribute(name, value);
};
const put = (el: HTMLElement, { x, y }: XY): void => {
  const [left, top] = [`${x}px`, `${y}px`];
  if (el.style.left !== left) el.style.left = left;
  if (el.style.top !== top) el.style.top = top;
};

/** Moves what React drew of a sketch to where things are now, and says where they stand, for the next frame. It makes nothing and takes nothing away, and does not touch what has not moved. */
export function drawOver(root: HTMLElement, plan: Plan, all: Geometry, driven: Solved["driven"], answered: boolean, held?: ReadonlyMap<string, string>): ReadonlyMap<string, string> {
  const { sheet, fields, units } = plan;
  const { linesFor, marks, spots, ties, kept } = layOut(plan, all, held);
  root.dataset["dragging"] = "true";
  for (const g of root.querySelectorAll<SVGGElement>(".rw-sketch__curve")) {
    const geo = all.get(g.dataset["id"]!);
    if (geo !== undefined) for (const [i, run] of runsOf(geo).entries()) set(g.children[i], "d", pathOf(sheet, run));
  }
  for (const c of root.querySelectorAll<SVGCircleElement>(".rw-sketch__point")) {
    const geo = all.get(c.dataset["id"]!);
    const at = geo?.kind === "point" ? sheet.to(geo.at) : null;
    if (at === null) continue;
    set(c, "cx", String(at.x));
    set(c, "cy", String(at.y));
  }
  const dims = new Map(fields.dimensions.map((x) => [x.id, { x, lines: linesFor(x) }]));
  for (const g of root.querySelectorAll<SVGGElement>(".rw-sketch__dimension[data-id]")) {
    const lines = dims.get(g.dataset["id"]!)?.lines;
    if (lines == null) continue;
    const d = dimensionPaths(sheet, lines);
    for (const [i, path] of [d.witness, d.line, d.arrows].entries()) set(g.children[i], "d", path);
  }
  for (const b of root.querySelectorAll<HTMLElement>(".rw-sketch__size[data-id]")) {
    const d = dims.get(b.dataset["id"]!);
    if (d === undefined) continue;
    const size = sizeOf(d.x, all, driven, answered);
    const at = labelAt(sheet, d.lines) ?? besideIt(sheet, d.x, all);
    if (at === null || (size === null && d.x.driven !== true)) continue;
    put(b, at);
    const [text, is] = [b.firstChild, labelText(d.x, size, units)];
    if (text !== null && text.nodeValue !== is) text.nodeValue = is;
  }
  const where = new Map(marks.map((m, i) => [`${m.id} ${m.of}`, spots[i]!]));
  for (const b of root.querySelectorAll<HTMLElement>(".rw-sketch__mark")) {
    const at = where.get(`${b.dataset["id"]} ${b.dataset["of"]}`);
    if (at !== undefined) put(b, at);
  }
  for (const [i, t] of root.querySelectorAll(".rw-sketch__tie").entries()) set(t, "d", ties[i] ?? "");
  return kept;
}
