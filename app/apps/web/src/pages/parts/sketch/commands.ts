/** What the tools, the keys and the pointer do to the drawing. */
import type { AppStore } from "../../../state/store.ts";
import type { Units } from "../../../state/types.ts";
import { fitting, kindOfConstraint } from "./constrain.ts";
import { kindOf, type NewDimension } from "./dims.ts";
import { begin, type DrawOptions } from "./draw.ts";
import { geometryOf, type Geometry } from "./geom.ts";
import { Draft, solves, toggleConstruction, withItem, without, type Entity, type P2, type SketchFields } from "./model.ts";
import { refKey, type Ref } from "../featureForm.ts";
import { sentence } from "../featureText.ts";
import type { SketchUi, Wording } from "./sketchUi.ts";
import { FORMS, isDrawTool, newForm, toolOf, type SketchTool } from "./tools.ts";
import { isWide, sizeText, WIDE_ANGLE } from "./values.ts";

export interface Deck {
  store: AppStore;
  ui: SketchUi;
}

const parts = (d: Deck) => d.store.getState().parts;
export const drawing = (d: Deck): SketchFields | null => parts(d).sketch?.fields ?? null;
const units = (d: Deck): Units => d.store.getState().ui.units;
const params = (d: Deck): string[] => (parts(d).doc?.params ?? []).map((p) => p.name);

/** Where everything is, as it was last solved. What is being dragged is where the drag began until it is let go. */
export function geometryNow(d: Deck): Geometry {
  const s = parts(d).sketch;
  if (s?.fields == null) return geometryOf({ on: {}, entities: [], constraints: [], dimensions: [], shapes: [] }, null);
  // The fields have the solved places; the solver's answer has the outlines of what its points do not say.
  const points = s.solved !== null && solves(s.solved) ? s.solved.points : {};
  return geometryOf(s.fields, { points: Object.fromEntries(Object.entries(points).filter(([id]) => id.includes("."))), ...(s.drawn === undefined ? {} : { drawn: s.drawn }) });
}

/** Takes a tool in hand. A constraint, with what it wants already picked, is put on at once. */
export function takeTool(d: Deck, tool: SketchTool): void {
  const { ui } = d;
  const { picks } = ui.get();
  const all = geometryNow(d);
  const things = picks.filter((id) => all.has(id));
  parts(d).clearSketchError();
  if (tool.startsWith("constrain:")) {
    const kind = kindOfConstraint(tool.slice("constrain:".length));
    const fit = fitting(kind, things.map((id) => all.get(id)!));
    if (fit !== null && "of" in fit) {
      void constrain(d, kind.type, fit.of);
      ui.set({ picks: [], drawing: null, form: null, sizes: null });
      return;
    }
    // Picked too much, or the wrong things: begin again.
    ui.set({ tool, picks: fit === null ? [] : things, drawing: null, form: null, sizes: null, field: null });
    return;
  }
  const form = FORMS[tool];
  ui.set({ tool, drawing: isDrawTool(tool) ? begin(tool) : null, form: form === undefined ? null : newForm(form, things, all), picks: tool === "dimension" ? things.slice(0, 2) : tool === "select" ? picks : [], sizes: null, field: null, wordingWhy: null, ghost: null });
}

/** The fewest and the most sides the document's polygon has. */
const SIDES = [3, 64] as const;

/** What a polygon or a text is to be, by its form; or why there is no such thing. */
export function drawOptions(d: Deck, tool: SketchTool, w: Wording): DrawOptions | { why: string } {
  const sides = Number(w.sides);
  if (tool === "polygon" && !(Number.isInteger(sides) && sides >= SIDES[0] && sides <= SIDES[1])) return { why: `Give a whole number of sides, ${SIDES[0]} to ${SIDES[1]}.` };
  const lettering = { text: w.text.trim(), font: w.font, height: "10 mm" };
  if (tool !== "text") return { sides, lettering };
  if (lettering.text === "") return { why: "Write what it says first." };
  const height = sizeText(w.height, "length", units(d), params(d));
  if ("why" in height) return { why: `Height: ${height.why}` };
  // Turned the other way is a turn too.
  const back = /^-\s*[\d.]/.test(w.turn.trim());
  const turn = sizeText(back ? w.turn.trim().slice(1) : w.turn, "angle", units(d), params(d));
  if ("why" in turn) return { why: `Turn: ${turn.why}` };
  const none = Number.parseFloat(turn.value) === 0;
  return { sides, lettering: { ...lettering, height: height.value, ...(none ? {} : { turn: `${back ? "-" : ""}${turn.value}` }), ...(w.align === "left" ? {} : { align: w.align }), ...(w.bold ? { bold: true } : {}), ...(w.italic ? { italic: true } : {}) } };
}

/** What the form of a text that is there begins with. */
export const wordingOf = (e: Entity, was: Wording): Wording => ({
  ...was,
  text: String(e["text"] ?? ""),
  font: String(e["font"] ?? was.font),
  height: String(e["height"] ?? was.height),
  turn: String(e["turn"] ?? "0 deg"),
  align: (e["align"] ?? "left") as Wording["align"],
  bold: e["bold"] === true,
  italic: e["italic"] === true,
});

/** Says a text that is there another way. */
export async function reword(d: Deck, id: string, w: Wording): Promise<string | null> {
  const fields = drawing(d);
  const said = drawOptions(d, "text", w);
  if ("why" in said) return said.why;
  if (fields === null) return "The sketch was closed.";
  const next = { ...fields, entities: fields.entities.map((e): Entity => (e.id !== id ? e : { id, type: "text", at: e.at!, ...said.lettering, ...(e.construction === true ? { construction: true } : {}) })) };
  const tried = await parts(d).tryDraw(next);
  if ("why" in tried) return plainWhy(tried.why);
  await parts(d).draw(next);
  return null;
}

export async function constrain(d: Deck, type: string, of: readonly string[]): Promise<void> {
  const fields = drawing(d);
  if (fields === null) return;
  const draft = new Draft(fields);
  draft.constrain(type, ...of);
  await parts(d).draw(draft.fields);
}

/** Puts what an edge, a corner or a flat face looks like on the sketch's plane in it; or says why it cannot, unless it is `known` to be seen there. */
export async function projectIn(d: Deck, from: Ref, known = false): Promise<string | null> {
  const got = known ? null : await parts(d).outlineOf(from);
  if (got !== null && "why" in got) return plainWhy(got.why);
  const fields = drawing(d);
  if (fields === null) return "The sketch was closed.";
  const same = fields.entities.find((e) => e.type === "projected" && refKey(e["from"] as Ref) === refKey(from) && (e["from"] as Ref)["component"] === from["component"]);
  if (same !== undefined) {
    d.ui.set({ picks: [same.id] });
    return "It is in the sketch already.";
  }
  const draft = new Draft(fields);
  const id = draft.projected(from, d.ui.get().construction);
  await parts(d).draw(draft.fields);
  d.ui.set({ picks: [id] });
  return null;
}

/** Removes what is picked. */
export function remove(d: Deck, ids: readonly string[]): void {
  const fields = drawing(d);
  if (fields === null || ids.length === 0) return;
  d.ui.set({ picks: [], field: null, sizes: null });
  void parts(d).draw(without(fields, ids));
}

export function construction(d: Deck): void {
  const fields = drawing(d);
  const { picks, construction: on } = d.ui.get();
  const curves = fields?.entities.filter((e) => picks.includes(e.id) && e.type !== "point") ?? [];
  if (fields === null || curves.length === 0) d.ui.set({ construction: !on });
  else void parts(d).draw(toggleConstruction(fields, picks));
}

export type SizeAnswer = { done: true } | { why: string } | { twice: true };

/** Gives a size to a dimension that is there (`id`), or makes one. One the rest of the sketch already sets is not made: it can only show the size. */
export function setSize(d: Deck, ...given: [id: string | null, dimension: NewDimension, typed: string, offset: P2 | null]): Promise<SizeAnswer> {
  // The sizes of one shape are typed quicker than each is solved: the next is put on what the one before it made.
  const next = (last.get(d.ui) ?? Promise.resolve()).then(() => size(d, ...given));
  last.set(d.ui, next);
  return next;
}
const last = new WeakMap<SketchUi, Promise<unknown>>();

async function size(d: Deck, id: string | null, dimension: NewDimension, typed: string, offset: P2 | null): Promise<SizeAnswer> {
  const said = sizeText(typed, kindOf(dimension), units(d), params(d));
  if ("why" in said) return said;
  const angle = kindOf(dimension) === "angle";
  if (angle && isWide(said.value)) return { why: WIDE_ANGLE };
  const fields = drawing(d);
  if (fields === null) return { why: "The sketch was closed." };
  const draft = new Draft(fields);
  const own = id ?? draft.dimension({ ...dimension, value: said.value });
  let next = draft.fields;
  if (id !== null) {
    next = withItem(fields, "dimensions", id, { value: said.value });
    next = { ...next, dimensions: next.dimensions.map(({ driven, ...x }) => (x.id === id || driven === undefined ? x : { ...x, driven })) };
  }
  const tried = await parts(d).tryDraw(next);
  if ("why" in tried) return { why: angle && /\b180\b/.test(tried.why) ? WIDE_ANGLE : plainWhy(tried.why) };
  if (id === null && tried.rules?.[own] !== undefined && tried.rules[own] !== "satisfied") return { twice: true };
  if (offset !== null) d.ui.set({ labels: { ...d.ui.get().labels, [own]: offset } });
  await parts(d).draw(next);
  return { done: true };
}

/** The session names the field first; the person is looking at it. */
export const plainWhy = (why: string): string => sentence(why.replace(/^(?:[a-z_]+\/)*\w+(?:\/\w+)*: /, "").replaceAll("`", ""));

/** A dimension that only shows what it measures. */
export async function showSize(d: Deck, id: string | null, dimension: NewDimension, offset: P2 | null): Promise<void> {
  const fields = drawing(d);
  if (fields === null) return;
  const draft = new Draft(fields);
  const own = id ?? draft.dimension({ ...dimension, driven: true });
  const next = id === null ? draft.fields : { ...fields, dimensions: fields.dimensions.map(({ value, ...x }) => (x.id === id ? { ...x, driven: true } : value === undefined ? x : { ...x, value })) };
  if (offset !== null) d.ui.set({ labels: { ...d.ui.get().labels, [own]: offset } });
  await parts(d).draw(next);
}

/** Does what the tool's form says. What keeps it from that goes on the form. */
export async function applyForm(d: Deck): Promise<void> {
  const { tool, form } = d.ui.get();
  const fields = drawing(d);
  const spec = FORMS[tool];
  if (form === null || fields === null || spec === undefined) return;
  const not = (why: string): void => d.ui.set({ form: { ...form, why } });
  const sizes: Record<string, string> = {};
  for (const f of spec.fields) {
    if (f.type === "size") {
      const said = sizeText(String(form.values[f.key] ?? ""), f.kind, units(d), params(d));
      if ("why" in said) return not(`${f.title}: ${said.why}`);
      sizes[f.key] = said.value;
    } else if (f.type === "count" && !(Number.isInteger(Number(form.values[f.key])) && Number(form.values[f.key]) >= 2)) return not(`${f.title}: Give a whole number, 2 or more.`);
  }
  const op = toolOf(tool, form, sizes, fields, geometryNow(d));
  if (op === null) return not("Pick what it is for first.");
  // Its sizes stay, for the next one.
  if (await parts(d).applyTool(op)) d.ui.set({ form: { ...form, why: null, picks: { of: [], by: [] }, active: "of" }, picks: [] });
}
