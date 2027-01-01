/**
 * Where things are on the canvas. React draws the sketch by it; a frame of a
 * drag is drawn by it into the elements React made, because a render of the
 * whole sketch takes more of a frame than there is to spare.
 */
import type { Units } from "../../../state/types.ts";
import { marksOf, spread, type Mark } from "./constrain.ts";
import { kindOf, linesOf, measure, placed, type DimensionLines } from "./dims.ts";
import type { Sheet } from "./frame.ts";
import { add, extent, mid, runsOf, type Geometry } from "./geom.ts";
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
}

interface XY {
  x: number;
  y: number;
}

export interface Layout {
  /** A pixel, in mm. */
  readonly gap: number;
  readonly offsetOf: (id: string) => P2;
  readonly marks: readonly Mark[];
  /** Where each of `marks` goes. */
  readonly spots: readonly XY[];
}

export function layOut({ fields, sheet, labels, field, shown }: Plan, all: Geometry): Layout {
  const gap = 1 / sheet.scale;
  const bounds = extent(all);
  const free = placed(fields.dimensions, all, bounds, gap);
  const offsetOf = (id: string): P2 => labels[id] ?? free.get(id) ?? [0, 0];
  const marks: Mark[] = [];
  const from: { at: XY; out: XY }[] = [];
  for (const m of marksOf(shown, all, bounds === null ? [0, 0] : mid(bounds.min, bounds.max))) {
    const [at, to] = [sheet.to(m.at), sheet.to(add(m.at, m.off, gap))];
    if (at === null || to === null) continue;
    marks.push(m);
    from.push({ at, out: { x: to.x - at.x, y: to.y - at.y } });
  }
  if (marks.length === 0) return { gap, offsetOf, marks, spots: [] };
  const numbers = fields.dimensions.flatMap((x) => {
    const at = x.id === field?.id ? null : labelAt(sheet, linesOf(x, all, offsetOf(x.id), gap));
    return at === null ? [] : [{ ...at, w: 46 }];
  });
  const typed = field === null ? null : labelAt(sheet, linesOf(field.dimension, all, field.offset, gap));
  return { gap, offsetOf, marks, spots: spread(from, typed === null ? numbers : [...numbers, { ...typed, w: 86 }]) };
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

/** What stands before the number. */
const PREFIX: Readonly<Record<string, string>> = { diameter: "⌀ ", radius: "R " };

export const labelText = (x: Pick<Dimension, "type" | "driven">, size: number, units: Units): string => {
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

/** Moves what React drew of a sketch to where things are now. It makes nothing and takes nothing away, and does not touch what has not moved. */
export function drawOver(root: HTMLElement, plan: Plan, all: Geometry, driven: Solved["driven"]): void {
  const { sheet, fields, units } = plan;
  const { gap, offsetOf, marks, spots } = layOut(plan, all);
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
  const dims = new Map(fields.dimensions.map((x) => [x.id, { x, lines: linesOf(x, all, offsetOf(x.id), gap) }]));
  for (const g of root.querySelectorAll<SVGGElement>(".rw-sketch__dimension[data-id]")) {
    const lines = dims.get(g.dataset["id"]!)?.lines;
    if (lines == null) continue;
    const d = dimensionPaths(sheet, lines);
    for (const [i, path] of [d.witness, d.line, d.arrows].entries()) set(g.children[i], "d", path);
  }
  for (const b of root.querySelectorAll<HTMLElement>(".rw-sketch__size[data-id]")) {
    const d = dims.get(b.dataset["id"]!);
    const at = labelAt(sheet, d?.lines ?? null);
    const size = d === undefined ? null : (driven?.[d.x.id] ?? measure(d.x, all));
    if (at === null || size === null) continue;
    put(b, at);
    const [text, is] = [b.firstChild, labelText(d!.x, size, units)];
    if (text !== null && text.nodeValue !== is) text.nodeValue = is;
  }
  const where = new Map(marks.map((m, i) => [`${m.id} ${m.of}`, spots[i]!]));
  for (const b of root.querySelectorAll<HTMLElement>(".rw-sketch__mark")) {
    const at = where.get(`${b.dataset["id"]} ${b.dataset["of"]}`);
    if (at !== undefined) put(b, at);
  }
}
