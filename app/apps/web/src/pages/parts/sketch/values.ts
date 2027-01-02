/** A size as a person types it and as the document writes it. */
import type { Units } from "../../../state/types.ts";
import { displayUnit, parseLiteral } from "../../../ui/fields/units.ts";
import { withParams, wordsIn } from "../paramNames.ts";
import { angleText, lengthText } from "../partUnits.ts";

export type SizeKind = "length" | "angle";

/**
 * A number, a number with a unit, or an expression. The names of the part's
 * parameters can stand by themselves, with or without `=` before them.
 */
export function sizeText(typed: string, kind: SizeKind, units: Units, params: readonly string[]): { value: string } | { why: string } {
  const text = typed.trim();
  const sample = kind === "length" ? "12 mm" : "30 deg";
  if (text === "") return { why: `Give a size, such as ${sample}.` };
  const n = text.startsWith("=") ? null : parseLiteral(text);
  if (n !== null) {
    if (n < 0 || (n === 0 && kind === "length")) return { why: "It has to be more than zero." };
    // To the last digit that was typed: a size is as long as it is said to be.
    return { value: /^[-+\d.eE]+$/.test(text) ? `${text.replace(/^\+/, "")} ${kind === "length" ? units : "deg"}` : text };
  }
  const known = new Set(params);
  const body = text.replace(/^=\s*/, "");
  if (body === "") return { why: `Say what it comes to, such as = ${params[0] ?? "params.width"} / 2.` };
  const names = wordsIn(body);
  // A bare word that is no parameter is a slip; the session judges what has a dot in it.
  if (!text.startsWith("=") && !names.some((w) => known.has(w)) && !/\b(params|rocket|c)\./.test(body)) return { why: `Give a size, such as ${sample}, or a parameter's name.` };
  return { value: withParams(`= ${body}`, params) };
}

/** The worker solves an angle on the side it is drawn on, which is half a turn at most. */
export const WIDE_ANGLE = "An angle in a sketch is 0 to 180 deg. Draw it on the other side.";
export const isWide = (value: string): boolean => ((parseLiteral(value) ?? 0) * 180) / Math.PI > 180 + 1e-9;

/** What it measures, as a field takes it: in the project's unit, to a ten-thousandth of it. */
export function measured(size: number, kind: SizeKind, units: Units): string {
  if (kind === "angle") return `${Number(size.toFixed(4))} deg`;
  return `${Number(((size / 1000) * displayUnit("length", units).per).toFixed(4))} ${units}`;
}

/** What stands on a dimension: a length has no unit of its own, for the whole sketch is in one. */
export const sizeLabel = (size: number, kind: SizeKind, units: Units): string => (kind === "angle" ? angleText(size) : lengthText(size, units).replace(/ \S+$/, ""));
/** The same with its unit, for what stands by itself. */
export const sizeWords = (size: number, kind: SizeKind, units: Units): string => (kind === "angle" ? angleText(size) : lengthText(size, units));
