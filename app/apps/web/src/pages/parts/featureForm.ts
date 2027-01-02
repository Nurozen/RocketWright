/**
 * The form of a feature's dialog, read from the definition the session gives
 * of its kind (`part_help`): the fields, their words, their choices, and when
 * each applies. Nothing here knows a kind by name, so a kind the document
 * gains has a dialog without a change to the page.
 */
import type { Units } from "../../state/index.ts";
import { displayUnit, parseLiteral } from "../../ui/fields/units.ts";

/** A reference as the document writes it: `{ face: "<lasting name>" }`, with its words. */
export type Ref = Readonly<Record<string, string>>;
export type Values = Readonly<Record<string, unknown>>;

export interface Choice {
  value: string;
  label: string;
  help: string;
}

interface FieldBase {
  key: string;
  title: string;
  help: string;
  /** What the document holds when nothing was said. */
  initial: unknown;
}

export type FormField = FieldBase &
  (
    | { type: "quantity"; dim: string; positive: boolean }
    /** Words with a form of their own, such as a thread's size; `sample` is one. */
    | { type: "text"; sample: string }
    | { type: "choice"; choices: readonly Choice[] }
    | { type: "flag" }
    /** `min` to `max` things of the kinds it `takes`; `many` is false for the one a field holds by itself. */
    | { type: "refs"; takes: readonly string[]; min: number; max: number; many: boolean }
    | { type: "profiles"; choices: readonly Choice[] }
  );

interface Rule {
  when: { key: string; is: readonly unknown[] }[];
  requires: readonly string[];
  /** These say nothing, and are not written, unless the rule holds. */
  guards: readonly string[];
}

export interface FeatureForm {
  kind: string;
  title: string;
  help: string;
  fields: readonly FormField[];
  required: readonly string[];
  rules: readonly Rule[];
  /** Fields a form cannot show, such as what is drawn in a sketch. They stay as they are. */
  beyond: readonly string[];
  example: Values;
}

type Json = Readonly<Record<string, unknown>>;

const object = (v: unknown): Json => (typeof v === "object" && v !== null && !Array.isArray(v) ? (v as Json) : {});
const array = (v: unknown): readonly unknown[] => (Array.isArray(v) ? v : []);
const text = (v: unknown): string => (typeof v === "string" ? v : "");

/** `new_body` as words. */
export const words = (key: string): string => (key.charAt(0).toUpperCase() + key.slice(1)).replaceAll("_", " ");

/** The part of a description that is for a person: not the spelling of a value, nor the names of other fields. */
function helpOf(description: string): string {
  const end = description.search(/ ?(?:Only when `|An? (?:\w+ )?(?:length|angle|number)\b[^.]*with its unit|A whole number,|[a-z_]+: [A-Z])/);
  return (end === -1 ? description : description.slice(0, end)).trim().replaceAll("`", "");
}

function choicesOf(p: Json): Choice[] {
  const description = text(p["description"]);
  const values = array(p["enum"]).filter((v): v is string => typeof v === "string");
  return values.map((value) => {
    const at = description.indexOf(`${value}: `);
    const rest = at === -1 ? "" : description.slice(at + value.length + 2);
    const end = values.map((v) => rest.indexOf(` ${v}: `)).filter((i) => i !== -1);
    return { value, label: words(value), help: rest.slice(0, end.length === 0 ? undefined : Math.min(...end)).trim() };
  });
}

/** The kinds of thing the references of `p` can be, or none when it is not a reference. */
function refKinds(p: Json): string[] {
  const of = p["$ref"] !== undefined ? [p] : array(p["anyOf"]).map(object);
  const kinds = of.map((o) => /^#\/\$defs\/ref_(\w+)$/.exec(text(o["$ref"]))?.[1]);
  return kinds.length > 0 && kinds.every((k) => k !== undefined) ? (kinds as string[]) : [];
}

function fieldOf(key: string, p: Json, example: unknown): FormField | null {
  const description = text(p["description"]);
  const base: FieldBase = { key, title: text(p["title"]) || words(key), help: helpOf(description), initial: p["default"] };
  const dim = p["x-unit-dimension"];
  if (typeof dim === "string") return { ...base, type: "quantity", dim, positive: /\bAbove 0\b|\bAt least 1\b/.test(description) };
  if (p["enum"] !== undefined) return { ...base, type: "choice", choices: choicesOf(p) };
  if (p["type"] === "boolean") return { ...base, type: "flag" };
  if (p["type"] === "string") return { ...base, type: "text", sample: text(example) };
  const one = refKinds(p);
  if (one.length > 0) return { ...base, type: "refs", takes: one, min: 1, max: 1, many: false };
  const each = refKinds(object(p["items"]));
  if (p["type"] === "array" && each.length > 0) return { ...base, type: "refs", takes: each, min: Number(p["minItems"] ?? 0), max: Number(p["maxItems"] ?? Infinity), many: true };
  const inner = object(p["properties"]);
  if (inner["sketch"] !== undefined && inner["pick"] !== undefined) return { ...base, type: "profiles", choices: choicesOf(object(inner["pick"])) };
  return null;
}

function ruleOf(r: Json): Rule {
  const when = array(object(r["if"])["allOf"]).flatMap((c) => Object.entries(object(object(c)["properties"])).map(([key, p]) => ({ key, is: array(object(p)["enum"]) })));
  const names = (v: unknown): string[] => array(v).filter((x): x is string => typeof x === "string");
  return {
    when,
    requires: names(object(r["then"])["required"]),
    guards: Object.entries(object(object(r["else"])["properties"])).flatMap(([key, v]) => (v === false ? [key] : [])),
  };
}

/** The form of one kind of feature, from its schema and example. */
export function featureForm(kind: string, schema: unknown, example?: unknown): FeatureForm {
  const s = object(schema);
  const all = Object.entries(object(s["properties"])).filter(([key]) => key !== "kind");
  const shown = object(object(example)["feature"]);
  const fields = all.map(([key, p]) => fieldOf(key, object(p), shown[key]));
  return {
    kind,
    title: text(s["title"]) || words(kind),
    help: text(s["description"]),
    fields: fields.filter((f) => f !== null),
    required: array(s["required"]).filter((k): k is string => typeof k === "string" && k !== "kind"),
    rules: array(s["allOf"]).map((r) => ruleOf(object(r))),
    beyond: all.flatMap(([key], i) => (fields[i] === null ? [key] : [])),
    example: shown,
  };
}

/** What of a new feature the form has no way to say, in words; empty when it can make one. */
export const cannotSay = (form: FeatureForm): string[] => form.beyond.filter((key) => form.required.includes(key)).map(words);

const valueOf = (form: FeatureForm, values: Values, key: string): unknown => values[key] ?? form.fields.find((f) => f.key === key)?.initial;
const holds = (form: FeatureForm, values: Values, r: Rule): boolean => r.when.every((w) => w.is.includes(valueOf(form, values, w.key)));

/** The fields that say something, given the others. */
export function shownFields(form: FeatureForm, values: Values): readonly FormField[] {
  const off = new Set(form.rules.filter((r) => !holds(form, values, r)).flatMap((r) => r.guards));
  return form.fields.filter((f) => !off.has(f.key));
}

export function isRequired(form: FeatureForm, values: Values, key: string): boolean {
  return form.required.includes(key) || form.rules.some((r) => r.requires.includes(key) && holds(form, values, r));
}

export const refsOf = (value: unknown): readonly Ref[] => (Array.isArray(value) ? value : value == null ? [] : [value]) as Ref[];
/** The kind of thing a reference is to, and its lasting name. */
export function refTarget(ref: Ref): { kind: string; name: string } {
  const [kind, name] = Object.entries(ref).find(([k]) => k !== "label" && k !== "component") ?? Object.entries(ref)[0] ?? ["", ""];
  return { kind, name };
}
export const refKey = (ref: Ref): string => Object.values(refTarget(ref)).join(" ");

/** The values a dialog for a new feature opens with. Sizes begin as the last feature of the kind had them. */
export function newValues(form: FeatureForm, last: Values | null, refs: Values): Values {
  const out: Record<string, unknown> = {};
  for (const f of form.fields) {
    if (refs[f.key] !== undefined) out[f.key] = refs[f.key];
    else if (f.type === "quantity") out[f.key] = String(last?.[f.key] ?? f.initial ?? form.example[f.key] ?? "");
    // An example is no answer to what only the person knows.
    else if (f.type === "text") out[f.key] = String(last?.[f.key] ?? f.initial ?? "");
    else if (f.type === "refs") out[f.key] = f.initial ?? (f.many ? [] : null);
    else if (f.type !== "profiles") out[f.key] = f.initial ?? (f.type === "flag" ? false : f.choices[0]?.value);
  }
  return out;
}

const isExpression = (v: string): boolean => v.trimStart().startsWith("=");

/** What was typed for a quantity, as the document writes it, or null when it is neither a value nor an expression. A bare number is in the unit on display. */
export function quantity(typed: string, dim: string, units: Units): string | number | null {
  const v = typed.trim();
  if (isExpression(v)) return v.replace(/^=\s*/, "") === "" ? null : v;
  const n = parseLiteral(v);
  if (n === null) return null;
  const bare = /^[-+\d.eE]+$/.test(v);
  if (dim === "dimensionless") return bare ? n : null;
  // As it was typed: `toSource` rounds to what a drag or an arrow needs, and a sixteenth of an inch has four decimals.
  const u = displayUnit(dim, units);
  return bare ? `${n} ${u.source ?? u.unit}` : v;
}

/** A quantity in the unit the page shows, or null for an expression or no value. */
export function shownNumber(typed: unknown, dim: string, units: Units): number | null {
  const v = quantity(String(typed ?? ""), dim, units);
  if (v === null || (typeof v === "string" && isExpression(v))) return null;
  const si = parseLiteral(v);
  return si === null ? null : si * displayUnit(dim, units).per;
}

const SAMPLE: Record<string, string> = { length: "20 mm", angle: "45 deg", dimensionless: "4" };

/** Why the form is not ready to be tried, by field. */
export function formProblems(form: FeatureForm, values: Values, units: Units): Readonly<Record<string, string>> {
  const out: Record<string, string> = {};
  for (const f of shownFields(form, values)) {
    const v = values[f.key];
    if (f.type === "quantity") {
      const typed = String(v ?? "").trim();
      if (typed === "" && !isRequired(form, values, f.key)) continue;
      const n = quantity(typed, f.dim, units);
      if (n === null) out[f.key] = `Give ${f.dim === "dimensionless" ? "a number" : `a value`}, such as ${SAMPLE[f.dim] ?? "1"}, or an expression that starts with =.`;
      else if (f.positive && !isExpression(typed) && (parseLiteral(n) ?? 1) <= 0) out[f.key] = "It has to be more than zero.";
    } else if (f.type === "text") {
      if (String(v ?? "").trim() === "" && isRequired(form, values, f.key)) out[f.key] = `Still to be given${f.sample === "" ? "" : `, such as ${f.sample}`}.`;
    } else if (f.type === "refs") {
      const n = refsOf(v).length;
      const least = f.many ? f.min : isRequired(form, values, f.key) ? 1 : 0;
      if (n < least) out[f.key] = least === 1 ? "Still to be picked." : `Pick ${least}; ${n === 0 ? "none is" : `${n} ${n === 1 ? "is" : "are"}`} picked.`;
    } else if (f.type === "profiles" && text(object(v)["sketch"]) === "") out[f.key] = "Choose the sketch.";
  }
  return out;
}

/** The fields as the document takes them: only those that say something. */
export function writtenFields(form: FeatureForm, values: Values, units: Units): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const f of shownFields(form, values)) {
    const v = values[f.key];
    if (f.type === "quantity") {
      const q = quantity(String(v ?? ""), f.dim, units);
      if (q !== null) out[f.key] = q;
    } else if (f.type === "text") {
      const said = String(v ?? "").trim();
      if (said !== "") out[f.key] = said;
    } else if (v != null) out[f.key] = v;
  }
  return out;
}

/** The fields that `was` has and that now say nothing, as the document is told of them: null. One that is left out stays as it was. */
export function clearedFields(form: FeatureForm, values: Values, was: Values): Record<string, null> {
  const empty = (v: unknown): boolean => v == null || (typeof v === "string" && v.trim() === "");
  return Object.fromEntries(shownFields(form, values).flatMap((f) => (was[f.key] != null && empty(values[f.key]) ? [[f.key, null]] : [])));
}

/** What `values` changes of `was`; empty when nothing. */
export function changedFields(form: FeatureForm, values: Values, was: Values, units: Units): Record<string, unknown> {
  const now = { ...writtenFields(form, values, units), ...clearedFields(form, values, was) };
  const same = (a: unknown, b: unknown): boolean => stable(a) === stable(b);
  const initial = (key: string): unknown => form.fields.find((f) => f.key === key)?.initial;
  return Object.fromEntries(Object.entries(now).filter(([key, v]) => !same(v ?? initial(key) ?? null, was[key] ?? initial(key))));
}

/** A label is only words for the name beside it. */
function stable(v: unknown): string {
  if (Array.isArray(v)) return `[${v.map(stable).join()}]`;
  if (typeof v !== "object" || v === null) return JSON.stringify(v) ?? "";
  const o = v as Json;
  return `{${Object.keys(o)
    .filter((k) => k !== "label")
    .toSorted()
    .map((k) => `${k}:${stable(o[k])}`)
    .join()}}`;
}
